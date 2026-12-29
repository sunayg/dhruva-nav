// SPDX-License-Identifier: GPL-3.0-or-later

// The buttons a plugin puts on the chart, the short sheet one opens, and the
// plugin's one switch, with the "Harbours" sample's words.

import 'package:dhruva/app.dart';
import 'package:dhruva/engine/engine_api.dart';
import 'package:dhruva/plugins/panel_rows.dart';
import 'package:dhruva/settings/ui_prefs.dart';
import 'package:dhruva/theme.dart';
import 'package:flutter_map/flutter_map.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:latlong2/latlong.dart';
import 'package:material_ui/material_ui.dart';

import 'package:dhruva_fakes/fake_engine_api.dart';

import 'fakes/test_view.dart';
import 'plugin_ui_support.dart';
import 'plugins/weather_support.dart' show stepsFrom;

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
  hints: const [],
  pickRows: pickRows,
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
        const PluginPanelInfoDto(
          menu: false,
          plugin: _id,
          panel: _list,
          title: '',
        ),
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
    expect(
      find.textContaining('2026-12-29', findRichText: true),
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
    expect(find.byKey(const Key('shortSheet')), findsOneWidget);
    expect(api.pressedChartButtons, [(_id, 'list')]);
    // A short sheet over a chart that is still there to use.
    final sheet = tester.getRect(find.byKey(const Key('shortSheet')));
    final map = tester.getRect(find.byType(FlutterMap));
    expect(sheet.height, closeTo(map.height / 2, 1));
    expect(chip('list'), findsNothing);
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
    expect(find.byKey(const Key('shortSheet')), findsNothing);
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
    expect(find.byKey(const Key('shortSheet')), findsNothing);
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
    expect(find.byKey(const Key('shortSheet')), findsNothing);
    expect(chip('list'), findsOneWidget);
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
    expect(find.byKey(const Key('shortSheet')), findsNothing);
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
    expect(find.byKey(const Key('shortSheet')), findsNothing);
    expect(chip('list'), findsNothing);
  });

  eachVariant('Hide and the switch agree', (tester, v) async {
    api.chartButtonList = [
      button('list', [text('3 harbours')], opens: _list),
    ];
    await start(tester, v);
    await tester.tap(chip('list'));
    await settle(tester);
    await tester.scrollUntilVisible(
      find.byKey(const Key('pluginPanelHide')),
      100,
      scrollable: find.descendant(
        of: find.byKey(const Key('shortSheet')),
        matching: find.byType(Scrollable),
      ),
    );
    expect(find.text('Hide Harbours'), findsOneWidget);
    await tester.tap(find.byKey(const Key('pluginPanelHide')));
    await settle(tester);
    expect(api.pluginShown(_id), isFalse);
    expect(chip('list'), findsNothing);
    expect(find.byKey(const Key('shortSheet')), findsNothing);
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
}
