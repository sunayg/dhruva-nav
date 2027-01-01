// SPDX-License-Identifier: GPL-3.0-or-later

// The buttons a plugin puts on the chart, the short sheet one opens, and the
// plugin's one switch, with the "Harbours" sample's words.

import 'package:dhruva/app.dart';
import 'package:dhruva/engine/engine_api.dart';
import 'package:dhruva/plugins/field_format.dart';
import 'package:dhruva/plugins/panel_units.dart';
import 'package:dhruva/plugins/panel_rows.dart';
import 'package:dhruva/settings/ui_prefs.dart';
import 'package:dhruva/theme.dart';
import 'package:dhruva/plugins/panel_view.dart';
import 'package:flutter/gestures.dart';
import 'package:flutter/services.dart';
import 'package:flutter_map/flutter_map.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:latlong2/latlong.dart';
import 'package:material_ui/material_ui.dart';

import 'package:dhruva_fakes/fake_engine_api.dart';

import 'fakes/test_view.dart';
import 'plugin_ui_support.dart';
import 'plugins/weather_support.dart' show stepsFrom;
import 'plugins/weather_support.dart' as w;

const _id = 'org.example.harbours';
const _list = 'list';
const _size = Size(500, 900);

var _clock = DateTime.utc(2026, 12, 29, 14);
int get _now => _clock.millisecondsSinceEpoch;

UiCellDto text(String t) =>
    UiCellDto(kind: UiCellKind.text, text: t, fieldIds: const []);

UiCellDto age(int minutes, {int? oldAfterMin}) => UiCellDto(
  kind: UiCellKind.age,
  utcMs: _now - minutes * 60000,
  oldAfterMs: oldAfterMin == null ? null : oldAfterMin * 60000,
  fieldIds: const [],
);

ChartButtonDto button(
  String id,
  List<UiCellDto> label, {
  String? opens,
  bool outsideOnly = false,
  PluginLevelDto level = PluginLevelDto.info,
}) => ChartButtonDto(
  plugin: _id,
  id: id,
  label: label,
  level: level,
  opens: opens,
  outsideOnly: outsideOnly,
);

UiNodeDto node(
  String id,
  UiKindDto kind, {
  List<UiNodeDto> children = const [],
  String? label,
  String? text,
  List<UiRowDto> pickRows = const [],
  double? number,
  double? min,
  double? max,
  GeoBoxDto? area,
}) => UiNodeDto(
  id: id,
  kind: kind,
  children: children,
  label: label,
  text: text,
  number: number,
  min: min,
  max: max,
  area: area,
  facts: const [],
  columns: const [],
  rows: const [],
  options: const [],
  cells: const [],
  hints: const [],
  pickRows: pickRows,
);

/// The panel over the chart, with a plugin's panel in it.
final _pluginPanel = find.ancestor(
  of: find.byType(PluginPanelView),
  matching: find.byKey(const Key('chartPanel')),
);

void main() {
  late FakeEngineApi api;

  setUp(() {
    _clock = DateTime.utc(2026, 12, 29, 14);
    LiveValues.now = () => _clock;
    api = FakeEngineApi();
  });
  tearDown(() {
    LiveValues.now = DateTime.now;
    api.close();
  });

  Future<void> start(
    WidgetTester tester,
    Variant v, {
    Size size = _size,
    bool panel = true,
    bool menu = false,
  }) async {
    tester.view.physicalSize = size;
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.reset);
    await installInto(
      api,
      offerOf(
        manifest: manifestOf(id: _id, name: 'Harbours'),
      ),
    );
    if (panel) {
      api.pluginPanelList = [
        PluginPanelInfoDto(menu: menu, plugin: _id, panel: _list, title: ''),
      ];
      api.panels[(_id, _list)] = node(
        'root',
        UiKindDto.column,
        children: [node('t', UiKindDto.text, text: 'The list')],
      );
    }
    await tester.pumpWidget(
      DhruvaApp(
        initialChartView: testView,
        api: api,
        initialMode: v.mode,
        initialSize: v.density == UiDensity.compact
            ? UiSize.compact
            : UiSize.comfortable,
      ),
    );
    await tester.pump(const Duration(milliseconds: 100));
    await tester.pump(const Duration(milliseconds: 100));
  }

  Future<void> settle(WidgetTester tester) async {
    for (var i = 0; i < 4; i++) {
      await tester.pump(const Duration(milliseconds: 100));
    }
  }

  Finder chip(String id) => find.byKey(Key('chartButton_${_id}_$id'));

  eachVariant('a button shows its text, time and age', (tester, v) async {
    api.chartButtonList = [
      button('list', [
        text('3 harbours'),
        UiCellDto(
          kind: UiCellKind.time,
          utcMs: DateTime.utc(2026, 12, 29, 12).millisecondsSinceEpoch,
          fieldIds: const [],
        ),
        age(3),
      ]),
    ];
    await start(tester, v);
    expect(chip('list'), findsOneWidget);
    expect(
      find.textContaining('3 harbours', findRichText: true),
      findsOneWidget,
    );
    expect(
      find.textContaining('3 min old', findRichText: true),
      findsOneWidget,
    );
    // A time near now is short, and the words lead to it.
    final at = DateTime.utc(2026, 12, 29, 12).millisecondsSinceEpoch;
    expect(
      find.textContaining(
        '3 harbours ${dayTime(at, const PanelUnits())}',
        findRichText: true,
      ),
      findsOneWidget,
    );
    final rect = tester.getRect(chip('list'));
    expect(rect.height, greaterThanOrEqualTo(v.floor));
    // Bottom left, inside the chart, clear of MOB.
    final map = tester.getRect(find.byType(FlutterMap));
    expect(rect.left, lessThan(map.center.dx));
    expect(rect.top, greaterThan(map.center.dy));
    expect(map.contains(rect.bottomLeft - const Offset(0, 1)), isTrue);
    expect(
      rect.overlaps(tester.getRect(find.byKey(const Key('mobButton')))),
      isFalse,
    );
  });

  eachVariant('the age moves on by itself', (tester, v) async {
    api.chartButtonList = [
      button('list', [age(0)]),
    ];
    await start(tester, v);
    expect(find.textContaining('just now', findRichText: true), findsOneWidget);
    _clock = _clock.add(const Duration(hours: 6));
    await tester.pump(LiveValues.ageTick);
    expect(find.textContaining('6 h old', findRichText: true), findsOneWidget);
    _clock = _clock.add(const Duration(days: 2));
    await tester.pump(LiveValues.ageTick);
    expect(
      find.textContaining('2 days old', findRichText: true),
      findsOneWidget,
    );
  });

  eachVariant('warning and old ages are in the caution colour', (
    tester,
    v,
  ) async {
    api.chartButtonList = [
      button('old', [age(120, oldAfterMin: 60)]),
      button('again', [text('Read again')], level: PluginLevelDto.warning),
      button('fresh', [age(3, oldAfterMin: 60)]),
    ];
    await start(tester, v);
    final caution = Theme.of(tester.element(chip('old')))
        .extension<DhruvaColors>()!
        .warning;
    // The colour the words are drawn in: the nearest span's that has one.
    Color? colourOf(String words) {
      final paragraph = tester
          .widgetList<RichText>(find.byType(RichText))
          .firstWhere((t) => t.text.toPlainText().contains(words));
      Color? walk(InlineSpan span, Color? inherited) {
        if (span is! TextSpan) return null;
        final colour = span.style?.color ?? inherited;
        if ((span.text ?? '').contains(words)) return colour;
        for (final child in span.children ?? const <InlineSpan>[]) {
          if (walk(child, colour) case final found?) return found;
        }
        return null;
      }

      return walk(paragraph.text, null);
    }

    expect(colourOf('2 h old'), caution);
    expect(colourOf('Read again'), caution);
    expect(colourOf('3 min old'), isNot(caution));
  });

  eachVariant('a button opens its panel at once', (tester, v) async {
    api.chartButtonList = [
      button('list', [text('3 harbours')], opens: _list),
    ];
    await start(tester, v);
    api.panels.remove((_id, _list)); // the plugin has not answered
    await tester.tap(chip('list'));
    await tester.pump();
    expect(_pluginPanel, findsOneWidget);
    expect(api.pressedChartButtons, [(_id, 'list')]);
    // Half of the page, over a chart that is still there to use.
    final sheet = tester.getRect(_pluginPanel);
    expect(sheet.height, closeTo(_size.height / 2, 1));
    expect(chip('list'), findsNothing);
  });

  eachVariant('a press refused with no words still says so', (tester, v) async {
    api.chartButtonList = [
      button('again', [text('Read again')]),
    ];
    api.pluginPressError = const BridgeError(
      kind: BridgeErrorKind.store,
      message: '',
    );
    await start(tester, v);
    await tester.tap(chip('again'));
    await settle(tester);
    expect(find.text('Something went wrong. Try again.'), findsOneWidget);
  });

  eachVariant('a button with no panel only tells the plugin', (
    tester,
    v,
  ) async {
    api.chartButtonList = [
      button('again', [text('Read again')]),
    ];
    await start(tester, v);
    await tester.tap(chip('again'));
    await settle(tester);
    expect(api.pressedChartButtons, [(_id, 'again')]);
    expect(_pluginPanel, findsNothing);
  });

  eachVariant('an outside-only button shows only when mid-chart is outside', (
    tester,
    v,
  ) async {
    const c = LatLng(18.92, 72.83);
    api.shownAreasByPlugin = {
      _id: [
        GeoBoxDto(
          south: c.latitude - 0.5,
          west: c.longitude - 0.5,
          north: c.latitude + 0.5,
          east: c.longitude + 0.5,
        ),
      ],
    };
    api.chartButtonList = [
      button('away', [text('No harbours here')], outsideOnly: true),
    ];
    await start(tester, v);
    expect(chip('away'), findsNothing);
    final map = tester.widget<FlutterMap>(find.byType(FlutterMap));
    map.mapController!.move(LatLng(c.latitude + 3, c.longitude), 11);
    await settle(tester);
    expect(chip('away'), findsOneWidget);
  });

  eachVariant('eight buttons make two rows and More', (tester, v) async {
    api.chartButtonList = [
      for (var i = 0; i < 8; i++) button('b$i', [text('Button $i')]),
    ];
    await start(tester, v);
    final shown = [
      for (var i = 0; i < 8; i++)
        if (chip('b$i').evaluate().isNotEmpty) tester.getRect(chip('b$i')),
    ];
    final more = find.byKey(const Key('chartButtonsMore'));
    expect(more, findsOneWidget);
    expect(find.text('More'), findsOneWidget);
    expect({
      ...shown.map((r) => r.top),
      tester.getRect(more).top,
    }, hasLength(2));
    final hidden = 8 - shown.length;
    await tester.tap(more);
    await tester.pumpAndSettle();
    await tester.tap(chip('b7'));
    await tester.pumpAndSettle();
    expect(hidden, greaterThan(0));
    expect(api.pressedChartButtons, [(_id, 'b7')]);
  });

  // A phone has room for one button and More (#250).
  for (final phone in const [Size(360, 780), Size(411, 914)]) {
    eachVariant('the button for an empty chart is never under More on a '
        '${phone.width.round()} px phone', (tester, v) async {
      const c = LatLng(18.92, 72.83);
      api.shownAreasByPlugin = {
        _id: [
          GeoBoxDto(
            south: c.latitude - 0.5,
            west: c.longitude - 0.5,
            north: c.latitude + 0.5,
            east: c.longitude + 0.5,
          ),
        ],
      };
      api.chartButtonList = [
        button('what', [text('Wind')]),
        button('which', [text('GFS'), age(360)]),
        button('get', [text('No harbours here. Get them')], outsideOnly: true),
      ];
      await start(tester, v, size: phone);
      final map = tester.widget<FlutterMap>(find.byType(FlutterMap));
      map.mapController!.move(LatLng(c.latitude + 3, c.longitude), 11);
      await settle(tester);
      expect(chip('get').hitTestable(), findsOneWidget);
      expect(
        find.textContaining('No harbours here', findRichText: true),
        findsOneWidget,
      );
      // What did not fit is still under More.
      if (find.byKey(const Key('chartButtonsMore')).evaluate().isNotEmpty) {
        await tester.tap(find.byKey(const Key('chartButtonsMore')));
        await tester.pumpAndSettle();
        expect(chip('which'), findsOneWidget);
      }
      expect(tester.takeException(), isNull);
    });
  }

  // A chart too low for the column keeps only what has to be seen.
  for (final small in const [Size(780, 360), Size(914, 411), Size(320, 480)]) {
    eachVariant('a warning stays on a ${small.width.round()} by '
        '${small.height.round()} window', (tester, v) async {
      api.chartButtonList = [
        button('what', [text('Wind')]),
        button('get', [text('Look out')], level: PluginLevelDto.warning),
      ];
      await start(tester, v, size: small);
      api.simulating.value = true;
      await settle(tester);
      expect(chip('get').hitTestable(), findsOneWidget);
      expect(chip('what'), findsNothing);
      expect(find.textContaining('SIMULATOR'), findsOneWidget);
      final mob = find.byKey(const Key('mobButton')).hitTestable();
      expect(mob, findsOneWidget);
      expect(
        tester.getRect(chip('get')).overlaps(tester.getRect(mob)),
        isFalse,
      );
      expect(tester.takeException(), isNull);
    });
  }

  const restKey = Key('chartButtonsRest');
  const low = Size(914, 411);

  eachVariant('a low chart keeps the rest behind one small button', (
    tester,
    v,
  ) async {
    api.chartButtonList = [
      button('what', [text('Wind')]),
      button('where', [text('Harbours')]),
      button('get', [text('Look out')], level: PluginLevelDto.warning),
    ];
    api.pluginNowMs = w.nowMs;
    api.fieldLayerList = [w.windLayer(look: FieldLookDto.shading)];
    api.fieldLegendBands = const [
      FieldLegendBandDto(lo: 0, argb: 0xFF400000, ground: 0),
      FieldLegendBandDto(lo: 5, argb: 0xFF800000, ground: 0),
    ];
    await start(tester, v, size: low);
    expect(chip('what'), findsNothing);
    expect(find.byKey(const Key('fieldScale')), findsNothing);
    final rest = find.byKey(restKey);
    expect(rest.hitTestable(), findsOneWidget);
    expect(tester.getSize(rest).height, greaterThanOrEqualTo(v.floor));
    expect(chip('get').hitTestable(), findsOneWidget);
    expect(
      find.descendant(of: rest, matching: find.text('Wind')),
      findsOneWidget,
    );
    expect(
      find.descendant(of: rest, matching: find.byIcon(Icons.expand_less)),
      findsOneWidget,
    );
    await tester.tap(rest);
    await tester.pumpAndSettle();
    final sheet = find.byType(BottomSheet);
    final key = find.descendant(
      of: sheet,
      matching: find.byKey(const Key('fieldScale')),
    );
    expect(key, findsOneWidget);
    expect(chip('where'), findsOneWidget);
    expect(
      tester.getRect(key).bottom,
      lessThanOrEqualTo(tester.getRect(chip('what')).top),
    );
    await tester.tap(chip('what'));
    await tester.pumpAndSettle();
    expect(sheet, findsNothing);
    expect(api.pressedChartButtons, [(_id, 'what')]);
    expect(tester.takeException(), isNull);
  });

  eachVariant('with only a colour key the small button says Colours', (
    tester,
    v,
  ) async {
    api.pluginNowMs = w.nowMs;
    api.fieldLayerList = [w.windLayer(look: FieldLookDto.shading)];
    api.fieldLegendBands = const [
      FieldLegendBandDto(lo: 0, argb: 0xFF400000, ground: 0),
      FieldLegendBandDto(lo: 5, argb: 0xFF800000, ground: 0),
    ];
    await start(tester, v, size: low);
    final rest = find.byKey(restKey);
    expect(
      find.descendant(of: rest, matching: find.text('Colours')),
      findsOneWidget,
    );
    await tester.tap(rest);
    await tester.pumpAndSettle();
    expect(find.byKey(const Key('fieldScale')), findsOneWidget);
    expect(find.text('Colours'), findsWidgets);
  });

  eachVariant('no small button with nothing hidden', (tester, v) async {
    api.chartButtonList = [
      button('get', [text('Look out')], level: PluginLevelDto.warning),
    ];
    await start(tester, v, size: low);
    expect(find.byKey(restKey), findsNothing);
  });

  eachVariant('no small button for what is not drawn in view', (
    tester,
    v,
  ) async {
    api.chartButtonList = [
      button('what', [text('Wind')]),
    ];
    api.drawnByPlugin[_id] = const [
      GeoBoxDto(south: -80, west: 100, north: -79, east: 101),
    ];
    await start(tester, v, size: low);
    expect(find.byKey(restKey), findsNothing);
  });

  eachVariant('a chart too low for one button shows no small one', (
    tester,
    v,
  ) async {
    api.chartButtonList = [
      button('what', [text('Wind')]),
    ];
    await start(tester, v, size: const Size(640, 100));
    expect(
      tester.getSize(find.byType(FlutterMap)).height,
      lessThan(v.floor + 8),
    );
    expect(find.byKey(restKey), findsNothing);
  });

  eachVariant('more warnings than the chart is high for scroll, and do not '
      'overflow', (tester, v) async {
    api.chartButtonList = [
      for (var i = 0; i < 9; i++)
        button('w$i', [text('Warning $i')], level: PluginLevelDto.warning),
    ];
    await start(tester, v, size: const Size(360, 640));
    expect(tester.takeException(), isNull);
    // The bottom one is in view, the top one a drag away.
    expect(chip('w8').hitTestable(), findsOneWidget);
    await tester.ensureVisible(chip('w0'));
    await tester.pumpAndSettle();
    expect(chip('w0').hitTestable(), findsOneWidget);
  });

  eachVariant('warnings stay out of More, however many, in their order', (
    tester,
    v,
  ) async {
    api.chartButtonList = [
      button('a', [text('One')]),
      button('b', [text('Two')]),
      button('c', [text('Three')]),
      button('d', [text('Look out')], level: PluginLevelDto.warning),
      button('e', [text('Also this')], level: PluginLevelDto.warning),
    ];
    await start(tester, v, size: const Size(360, 780));
    expect(chip('d').hitTestable(), findsOneWidget);
    expect(chip('e').hitTestable(), findsOneWidget);
    expect(find.byKey(const Key('chartButtonsMore')), findsOneWidget);
    final d = tester.getRect(chip('d'));
    final e = tester.getRect(chip('e'));
    expect(d.top < e.top || d.left < e.left, isTrue);
    expect(tester.takeException(), isNull);
  });

  eachVariant('with three strips on a small window the buttons go and strips '
      'stay', (tester, v) async {
    api.chartButtonList = [
      button('list', [text('3 harbours')]),
    ];
    await start(tester, v, size: const Size(360, 560));
    api.simulating.value = true;
    api.pluginLayerList = const [];
    await settle(tester);
    expect(find.byType(FlutterMap), findsOneWidget);
    expect(chip('list'), findsNothing);
    expect(find.textContaining('SIMULATOR'), findsOneWidget);
  });

  eachVariant('the plugin stopping closes its sheet and removes its buttons', (
    tester,
    v,
  ) async {
    api.chartButtonList = [
      button('list', [text('3 harbours')], opens: _list),
    ];
    await start(tester, v);
    await tester.tap(chip('list'));
    await settle(tester);
    expect(find.text('The list'), findsOneWidget);
    api.chartButtonList = [];
    api.pluginPanelList = [];
    api.setPluginState(_id, PluginStateDto.stopped);
    await settle(tester);
    expect(_pluginPanel, findsNothing);
    expect(chip('list'), findsNothing);
  });

  eachVariant('the short sheet carries MOB and closes again', (
    tester,
    v,
  ) async {
    api.chartButtonList = [
      button('list', [text('3 harbours')], opens: _list),
    ];
    await start(tester, v);
    await tester.tap(chip('list'));
    await settle(tester);
    expect(find.byKey(const Key('mobButton')), findsOneWidget);
    await tester.tap(find.byKey(const Key('pluginPanelClose')));
    await settle(tester);
    expect(_pluginPanel, findsNothing);
    expect(chip('list'), findsOneWidget);
  });

  eachVariant('Back goes one page back in the short sheet, then closes it', (
    tester,
    v,
  ) async {
    api.chartButtonList = [
      button('list', [text('3 harbours')], opens: _list),
    ];
    await start(tester, v);
    api.panels[(_id, _list)] = node(
      'root',
      UiKindDto.column,
      children: [
        const UiNodeDto(
          id: 'back',
          kind: UiKindDto.button,
          label: '‹ Harbours',
          children: [],
          facts: [],
          columns: [],
          rows: [],
          options: [],
          cells: [],
          hints: [UiHintDto(name: 'nav', value: 'back')],
          pickRows: [],
        ),
      ],
    );
    await tester.tap(chip('list'));
    await settle(tester);
    await tester.binding.handlePopRoute();
    await settle(tester);
    expect(api.uiActions.map((a) => a.node), ['back']);
    expect(_pluginPanel, findsOneWidget);

    // The plugin shows the page under it: now Back closes the panel, then
    // asks, then leaves.
    api.panels[(_id, _list)] = node('root', UiKindDto.column);
    api.emitPluginEvent(
      const PluginEventDto(
        kind: PluginEventKind.panelChanged,
        plugin: _id,
        panel: _list,
        extensions: [],
        names: [],
      ),
    );
    await settle(tester);
    final calls = <String>[];
    tester.binding.defaultBinaryMessenger.setMockMethodCallHandler(
      SystemChannels.platform,
      (call) async {
        calls.add(call.method);
        return null;
      },
    );
    addTearDown(
      () => tester.binding.defaultBinaryMessenger.setMockMethodCallHandler(
        SystemChannels.platform,
        null,
      ),
    );
    await tester.binding.handlePopRoute();
    await settle(tester);
    expect(_pluginPanel, findsNothing);
    expect(find.text('Press again to leave'), findsNothing);
    await tester.binding.handlePopRoute();
    await tester.pump();
    expect(find.text('Press again to leave'), findsOneWidget);
    expect(calls, isNot(contains('SystemNavigator.pop')));
    await tester.binding.handlePopRoute();
    await tester.pump();
    expect(calls, contains('SystemNavigator.pop'));
  });

  eachVariant('an alarm closes a panel opened from a button', (
    tester,
    v,
  ) async {
    api.chartButtonList = [
      button('list', [text('3 harbours')], opens: _list),
    ];
    await start(tester, v);
    await tester.tap(chip('list'));
    await settle(tester);
    api.emitAnchor(
      const AnchorStateDto(
        kind: AnchorStateKind.dragging,
        isAlarm: true,
        distanceM: 60,
        bearingDeg: 0,
      ),
    );
    await settle(tester);
    expect(_pluginPanel, findsNothing);
    expect(chip('list'), findsNothing);
  });

  eachVariant('removing a plugin takes its buttons and panel', (
    tester,
    v,
  ) async {
    api.chartButtonList = [
      button('list', [text('3 harbours')], opens: _list),
    ];
    await start(tester, v);
    await tester.tap(chip('list'));
    await settle(tester);
    // As the engine does: the buttons and panels go, and it says so.
    api.chartButtonList = [];
    api.pluginPanelList = [];
    await api.pluginRemove(_id);
    api.emitChartButtonsChanged();
    await settle(tester);
    expect(_pluginPanel, findsNothing);
    expect(chip('list'), findsNothing);
  });

  eachVariant('a button\'s panel has the one switch, and no Hide', (
    tester,
    v,
  ) async {
    api.chartButtonList = [
      button('list', [text('3 harbours')], opens: _list),
    ];
    await start(tester, v, menu: true);
    await tester.tap(chip('list'));
    await settle(tester);
    expect(find.textContaining('Hide'), findsNothing);
    final shown = find.byKey(const Key('pluginPanelShown'));
    expect(shown, findsOneWidget);
    await tester.tap(shown);
    await settle(tester);
    expect(api.pluginShown(_id), isFalse);
    // The panel stays: the switch turns it back on.
    await tester.tap(shown);
    await settle(tester);
    expect(api.pluginShown(_id), isTrue);
    await tester.tap(find.byKey(const Key('pluginPanelClose')));
    await settle(tester);
    expect(chip('list'), findsOneWidget);
  });

  group('with nothing shown', () {
    eachVariant('the time bar goes and chart time returns to now', (
      tester,
      v,
    ) async {
      api.fieldLayerList = [
        FieldLayerDto(
          id: 'f',
          plugin: _id,
          quantity: FieldQuantityDto.wind,
          source: 'Made up',
          runMs: api.pluginNowMs,
          validTimes: stepsFrom(api.pluginNowMs, 24),
          on_: true,
          look: FieldLookDto.barbs,
          looks: const [FieldLookDto.barbs],
          wash: true,
          marks: false,
          inRangeAtChartTime: true,
          stopped: false,
          generation: 1,
        ),
      ];
      await start(tester, v, panel: false);
      expect(find.byKey(const Key('timeBar')), findsOneWidget);
      api.setChartTime(api.pluginNowMs + 3600000);
      await api.setPluginShown(_id, false);
      await settle(tester);
      expect(find.byKey(const Key('timeBar')), findsNothing);
      expect(api.chartTime().isNow, isTrue);
    });
  });

  // Menu, the tap, the finished chip and the keyboard.

  const other = 'other';

  PluginPanelInfoDto info(String panel, {bool menu = true}) =>
      PluginPanelInfoDto(menu: menu, plugin: _id, panel: panel, title: '');

  void addPanel(String panel, String words) {
    api.panels[(_id, panel)] = node(
      'root',
      UiKindDto.column,
      children: [node('t_$panel', UiKindDto.text, text: words)],
    );
  }

  PluginEventDto ask(PluginEventKind kind, {String? panel}) => PluginEventDto(
    kind: kind,
    plugin: _id,
    panel: panel,
    extensions: const [],
    names: const [],
  );

  Future<void> emit(WidgetTester tester, PluginEventDto e) async {
    api.emitPluginEvent(e);
    await tester.pumpAndSettle();
  }

  Future<void> openMenu(WidgetTester tester) async {
    final menu = find.byKey(const Key('menuButton')).hitTestable();
    if (menu.evaluate().isNotEmpty) {
      await tester.tap(menu);
      await tester.pumpAndSettle();
    }
  }

  Future<void> openFromMenu(WidgetTester tester, String panel) async {
    await openMenu(tester);
    final row = find.byKey(Key('menuExtra_$_id/$panel'));
    await tester.ensureVisible(row);
    await tester.pumpAndSettle();
    await tester.tap(row);
    await tester.pumpAndSettle();
  }

  Future<void> pressChip(WidgetTester tester, Variant v, {Size? size}) async {
    api.chartButtonList = [
      button('list', [text('Harbours')], opens: _list),
    ];
    await start(tester, v, size: size ?? _size);
    addPanel(other, 'The other one');
    api.pluginPanelList = [info(_list, menu: false), info(other, menu: false)];
    await emit(tester, ask(PluginEventKind.stateChanged));
    await tester.tap(chip('list'));
    await tester.pumpAndSettle();
  }

  eachVariant('panels with menu false are not in the menu', (tester, v) async {
    await start(tester, v, panel: false);
    api.pluginPanelList = [info(_list, menu: false), info(other)];
    addPanel(other, 'The other one');
    await emit(tester, ask(PluginEventKind.stateChanged));
    await openMenu(tester);
    expect(find.byKey(const Key('menuExtra_$_id/$other')), findsOneWidget);
    expect(find.byKey(const Key('menuExtra_$_id/$_list')), findsNothing);
  });

  // Two panels of one plugin, titled, with its Menu open.
  Future<void> menuOfTwo(
    WidgetTester tester,
    Variant v, {
    required bool listInMenu,
  }) async {
    await start(tester, v, panel: false);
    addPanel(_list, 'The list');
    addPanel(other, 'The other one');
    api.pluginPanelList = [
      PluginPanelInfoDto(
        menu: listInMenu,
        plugin: _id,
        panel: _list,
        title: 'List',
      ),
      const PluginPanelInfoDto(
        menu: true,
        plugin: _id,
        panel: other,
        title: 'Other',
      ),
    ];
    await emit(tester, ask(PluginEventKind.stateChanged));
    await openMenu(tester);
  }

  Finder menuRow(String panel, String label) => find.descendant(
    of: find.byKey(Key('menuExtra_$_id/$panel')),
    matching: find.text(label),
  );

  eachVariant('a hidden panel adds no title to the menu row', (
    tester,
    v,
  ) async {
    await menuOfTwo(tester, v, listInMenu: false);
    expect(menuRow(other, 'Harbours'), findsOneWidget);
  });

  eachVariant('two menu rows of one plugin are told apart by title', (
    tester,
    v,
  ) async {
    await menuOfTwo(tester, v, listInMenu: true);
    expect(menuRow(_list, 'Harbours: List'), findsOneWidget);
    expect(menuRow(other, 'Harbours: Other'), findsOneWidget);
  });

  eachVariant('close-panel closes the sheet, and beside the chart too', (
    tester,
    v,
  ) async {
    await pressChip(tester, v);
    expect(find.text('The list'), findsOneWidget);
    await emit(tester, ask(PluginEventKind.closePanel));
    expect(find.text('The list'), findsNothing);

    // From the Menu, as a modal sheet.
    api.pluginPanelList = [info(_list), info(other)];
    await emit(tester, ask(PluginEventKind.stateChanged));
    await openFromMenu(tester, _list);
    expect(_pluginPanel, findsOneWidget);
    await emit(tester, ask(PluginEventKind.closePanel));
    expect(_pluginPanel, findsNothing);

    // Beside the chart.
    tester.view.physicalSize = const Size(1400, 900);
    await tester.pumpAndSettle();
    await openFromMenu(tester, _list);
    expect(find.byKey(const Key('pluginSidePanel')), findsOneWidget);
    await emit(tester, ask(PluginEventKind.closePanel));
    expect(find.byKey(const Key('pluginSidePanel')), findsNothing);
  });

  eachVariant('a button opens its panel on a window too narrow to have it '
      'beside the chart', (tester, v) async {
    final compact = v.density == UiDensity.compact;
    await pressChip(tester, v, size: Size(compact ? 950 : 1000, 800));
    expect(find.text('The list'), findsOneWidget);
  });

  eachVariant('open-panel swaps the sheet', (tester, v) async {
    await pressChip(tester, v);
    await emit(tester, ask(PluginEventKind.openPanel, panel: other));
    expect(find.text('The other one'), findsOneWidget);
    expect(find.text('The list'), findsNothing);
    expect(_pluginPanel, findsOneWidget);

    await tester.tap(find.byKey(const Key('pluginPanelClose')));
    await tester.pumpAndSettle();
    api.pluginPanelList = [info(_list), info(other)];
    await emit(tester, ask(PluginEventKind.stateChanged));
    await openFromMenu(tester, _list);
    await emit(tester, ask(PluginEventKind.openPanel, panel: other));
    expect(find.text('The other one'), findsOneWidget);
    expect(find.text('The list'), findsNothing);
    expect(_pluginPanel, findsOneWidget);
    // The sheet that took its place can be closed too.
    await emit(tester, ask(PluginEventKind.closePanel));
    expect(_pluginPanel, findsNothing);
  });

  eachVariant(
    'an open-panel that comes after the person closed the sheet is ignored',
    (tester, v) async {
      await pressChip(tester, v);
      await tester.tap(find.byKey(const Key('pluginPanelClose')));
      await tester.pumpAndSettle();
      // Soon after the press: the plugin's answer to it.
      _clock = _clock.add(const Duration(seconds: 1));
      await emit(tester, ask(PluginEventKind.openPanel, panel: other));
      expect(find.text('The other one'), findsOneWidget);

      await tester.tap(find.byKey(const Key('pluginPanelClose')));
      await tester.pumpAndSettle();
      _clock = _clock.add(const Duration(seconds: 3));
      await emit(tester, ask(PluginEventKind.openPanel, panel: other));
      expect(find.text('The other one'), findsNothing);
    },
  );

  eachVariant('the menu panel of a plugin with something to show starts with '
      'Show on the chart', (tester, v) async {
    await start(tester, v);
    api.pluginPanelList = [info(_list)];
    await emit(tester, ask(PluginEventKind.stateChanged));
    const theSwitch = Key('pluginPanelShown');
    // Nothing of its own on the chart yet.
    await openFromMenu(tester, _list);
    expect(find.byKey(theSwitch), findsNothing);
    await tester.tap(find.byKey(const Key('pluginPanelClose')));
    await tester.pumpAndSettle();

    api.chartButtonList = [
      button('list', [text('Harbours')]),
    ];
    api.emitChartButtonsChanged();
    await tester.pumpAndSettle();
    await openFromMenu(tester, _list);
    expect(find.text('Show on the chart'), findsOneWidget);
    expect(
      tester.getRect(find.byKey(theSwitch)).bottom,
      lessThan(tester.getRect(find.text('The list')).top + 1),
    );
    await tester.tap(find.byKey(theSwitch));
    await tester.pumpAndSettle();
    expect(api.pluginShown(_id), isFalse);
    // Off, it stays: the way back.
    await tester.tap(find.byKey(theSwitch));
    await tester.pumpAndSettle();
    expect(api.pluginShown(_id), isTrue);
  });

  group('what the plugin draws', () {
    // Round the view the tests open on, and a place well away from it.
    const here = LatLng(18.92, 72.83);
    const away = LatLng(41.5, -71.5);
    const drawn = [GeoBoxDto(south: 18.8, west: 72.7, north: 19.0, east: 72.9)];

    Future<void> move(WidgetTester tester, LatLng to, [double zoom = 9]) async {
      final map = tester.widget<FlutterMap>(find.byType(FlutterMap));
      map.mapController!.move(to, zoom);
      await settle(tester);
    }

    void layerChanged() => api.emitPluginEvent(
      const PluginEventDto(
        kind: PluginEventKind.layerChanged,
        plugin: _id,
        layer: 'ring',
        extensions: [],
        names: [],
      ),
    );

    List<ChartButtonDto> three() => [
      button('list', [text('5 routes')], opens: _list),
      button('again', [text('Read again')]),
      button('old', [text('Too old')], level: PluginLevelDto.warning),
    ];

    eachVariant('its buttons go when the chart leaves it, and come back; a '
        'warning stays', (tester, v) async {
      api.drawnByPlugin[_id] = drawn;
      api.chartButtonList = three();
      await start(tester, v);
      expect(chip('list'), findsOneWidget);
      expect(chip('again'), findsOneWidget);
      await move(tester, away);
      expect(chip('list'), findsNothing);
      expect(chip('again'), findsNothing);
      expect(chip('old').hitTestable(), findsOneWidget);
      await move(tester, here);
      expect(chip('list'), findsOneWidget);
      expect(chip('again'), findsOneWidget);
    });

    eachVariant('a plugin that draws nothing keeps them', (tester, v) async {
      api.chartButtonList = three();
      await start(tester, v);
      await move(tester, away);
      expect(chip('list'), findsOneWidget);
      expect(chip('again'), findsOneWidget);
    });

    eachVariant('they follow a change of the layers', (tester, v) async {
      api.chartButtonList = three();
      await start(tester, v);
      await move(tester, away);
      api.drawnByPlugin[_id] = drawn;
      layerChanged();
      await settle(tester);
      expect(chip('list'), findsNothing);
      api.drawnByPlugin.clear();
      layerChanged();
      await settle(tester);
      expect(chip('list'), findsOneWidget);
    });

    eachVariant('they stay when it cannot be told', (tester, v) async {
      api.drawnByPlugin[_id] = drawn;
      api.pluginInViewError = StateError('no');
      api.chartButtonList = three();
      await start(tester, v);
      await move(tester, away);
      expect(chip('list'), findsOneWidget);
    });

    eachVariant('a view past the date line is asked as it is', (
      tester,
      v,
    ) async {
      api.drawnByPlugin[_id] = const [
        GeoBoxDto(south: -1, west: -180, north: 1, east: -179.5),
      ];
      api.chartButtonList = three();
      await start(tester, v);
      // The middle is just short of 180; the chart runs on past it.
      await move(tester, const LatLng(0, 179.9), 6);
      expect(chip('list'), findsOneWidget);
      await move(tester, const LatLng(0, 160), 6);
      expect(chip('list'), findsNothing);
    });
  });

  eachVariant('a tap outside everything shown offers the outside-only button', (
    tester,
    v,
  ) async {
    api.chartButtonList = [
      button('get', [text('Get harbours here')], outsideOnly: true),
    ];
    api.shownAreasByPlugin[_id] = const [
      GeoBoxDto(south: -90, west: -180, north: 90, east: 180),
    ];
    await start(tester, v);
    final offer = find.byKey(const Key('outsideButton_${_id}_get'));
    final centre = tester.getCenter(find.byType(FlutterMap));
    // In the menu of the place: a tap on open water opens nothing.
    Future<void> menuAt() => tester.tapAt(
      centre,
      buttons: kSecondaryButton,
      kind: PointerDeviceKind.mouse,
    );
    await menuAt();
    await tester.pumpAndSettle(const Duration(milliseconds: 400));
    expect(offer, findsNothing);
    await tester.binding.handlePopRoute();
    await tester.pumpAndSettle();

    api.shownAreasByPlugin[_id] = const [];
    await menuAt();
    await tester.pumpAndSettle(const Duration(milliseconds: 400));
    expect(offer, findsOneWidget);
    expect(tester.getSize(offer).height, greaterThanOrEqualTo(v.floor));
    await tester.tap(offer);
    await tester.pumpAndSettle();
    expect(offer, findsNothing);
    expect(api.pressedChartButtons, [(_id, 'get')]);
  });

  PluginJobDto job(int id, {bool showed = false, bool failed = false}) =>
      PluginJobDto(
        plugin: _id,
        job: id,
        panel: _list,
        state: failed ? PluginJobState.failed : PluginJobState.done,
        text: 'Done',
        showed: showed,
      );

  eachVariant(
    'the chip of a job that showed fields goes after 4 s; any other result '
    'stays',
    (tester, v) async {
      await start(tester, v);
      for (final kept in [job(1), job(2, failed: true)]) {
        api.emitPluginJobs([kept]);
        await tester.pump(const Duration(seconds: 10));
        expect(api.dismissedJobs, isEmpty);
      }
      api.emitPluginJobs([job(3, showed: true)]);
      await tester.pump(const Duration(milliseconds: 3900));
      expect(api.dismissedJobs, isEmpty);
      await tester.pump(const Duration(milliseconds: 200));
      expect(api.dismissedJobs, [(_id, 3)]);
    },
  );

  for (final fromMenu in [true, false]) {
    eachVariant(
      'the field in use is above the keyboard, ${fromMenu ? 'in the '
                'modal sheet' : 'in the short sheet'}',
      (tester, v) async {
        if (!fromMenu) {
          await pressChip(tester, v);
          await tester.tap(find.byKey(const Key('pluginPanelClose')));
          await tester.pumpAndSettle();
        } else {
          await start(tester, v);
          api.pluginPanelList = [info(_list)];
        }
        api.panels[(_id, _list)] = node(
          'root',
          UiKindDto.column,
          children: [
            for (var i = 0; i < 12; i++)
              node('l$i', UiKindDto.text, text: 'Line $i'),
            node('name', UiKindDto.textField, label: 'Name'),
            node(
              'n',
              UiKindDto.number,
              label: 'Days',
              number: 1,
              min: 0,
              max: 9,
            ),
            node(
              'a',
              UiKindDto.area,
              label: 'Area',
              area: const GeoBoxDto(south: 1, west: 2, north: 3, east: 4),
            ),
          ],
        );
        await emit(tester, ask(PluginEventKind.stateChanged));
        if (fromMenu) {
          await openFromMenu(tester, _list);
        } else {
          await tester.tap(chip('list'));
          await tester.pumpAndSettle();
        }
        addTearDown(tester.view.resetViewInsets);
        final list = find
            .descendant(of: _pluginPanel, matching: find.byType(Scrollable))
            .first;

        Future<void> use(Key key) async {
          await tester.scrollUntilVisible(
            find.byKey(key),
            60,
            scrollable: list,
          );
          await tester.pumpAndSettle();
          await tester.tap(find.byKey(key));
          tester.view.viewInsets = const FakeViewPadding(bottom: 300);
          await tester.pumpAndSettle();
          final rect = tester.getRect(find.byKey(key));
          expect(
            rect.bottom,
            lessThanOrEqualTo(_size.height - 300),
            reason: '$key',
          );
          expect(find.byKey(key).hitTestable(), findsOneWidget, reason: '$key');
          FocusManager.instance.primaryFocus?.unfocus();
          tester.view.resetViewInsets();
          await tester.pumpAndSettle();
        }

        await use(const Key('panelText_name'));
        await use(const Key('panelNumber_n'));
        await tester.scrollUntilVisible(
          find.byKey(const Key('areaTypeButton_a')),
          60,
          scrollable: list,
        );
        await tester.tap(find.byKey(const Key('areaTypeButton_a')));
        await tester.pumpAndSettle();
        await use(const Key('areaEast_a'));
        expect(tester.takeException(), isNull);
      },
    );
  }
}
