// SPDX-License-Identifier: GPL-3.0-or-later

// The cases added to the plugin API before 1.0 (plan Task 21): the new
// quantities in the user's units, relative angles, the area picker, the
// data table and the data chart. Every case runs in both sizes (Linux and
// Android density), Day and Night.

import 'package:dhruva/engine/engine_api.dart';
import 'package:dhruva/plugins/area_pick.dart';
import 'package:dhruva/plugins/panel_units.dart';
import 'package:dhruva/plugins/panel_view.dart';
import 'package:dhruva/plugins/panel_widgets.dart';
import 'package:dhruva/settings/ui_prefs.dart';
import 'package:dhruva/tides/tide_prefs.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';

import 'package:dhruva_fakes/fake_engine_api.dart';

import 'plugin_ui_support.dart';

const _panel = 'main';

UiNodeDto node(
  String id,
  UiKindDto kind, {
  List<UiNodeDto> children = const [],
  String? label,
  QuantityDto? quantity,
  double? number,
  List<String> columns = const [],
  List<List<UiCellDto>> cells = const [],
  UiChartDto? chart,
  GeoBoxDto? area,
}) => UiNodeDto(
  id: id,
  kind: kind,
  children: children,
  label: label,
  quantity: quantity,
  number: number,
  facts: const [],
  columns: columns,
  rows: const [],
  chart: chart,
  options: const [],
  area: area,
  cells: cells,
  hints: const [],
  pickRows: const [],
);

UiNodeDto column(List<UiNodeDto> kids) =>
    node('root', UiKindDto.column, children: kids);

UiNodeDto value(String id, QuantityDto q, double v) =>
    node(id, UiKindDto.value, label: 'L$id', quantity: q, number: v);

UiCellDto num(double v, QuantityDto q) => UiCellDto(
  kind: UiCellKind.number,
  number: v,
  quantity: q,
  fieldIds: const [],
);
UiCellDto time(int ms) =>
    UiCellDto(kind: UiCellKind.time, utcMs: ms, fieldIds: const []);
UiCellDto where(double lat, double lon) => UiCellDto(
  kind: UiCellKind.position,
  at: LatLonDto(lat: lat, lon: lon),
  fieldIds: const [],
);
UiCellDto words(String t) =>
    UiCellDto(kind: UiCellKind.text, text: t, fieldIds: const []);

final _noon = DateTime.utc(2026, 12, 23, 12, 0).millisecondsSinceEpoch;

/// A device zone of +5:30, whatever the test machine's own.
Duration _ist(DateTime _) => const Duration(hours: 5, minutes: 30);

void main() {
  late FakeEngineApi api;

  setUp(() async {
    api = FakeEngineApi();
    await installInto(api, offerOf());
  });
  tearDown(() => api.close());

  Widget view({
    BearingMode bearings = BearingMode.trueOnly,
    PanelUnits units = const PanelUnits(),
    Future<GeoBoxDto?> Function(GeoBoxDto? initial)? pickArea,
  }) => PluginPanelView(
    api: api,
    plugin: ringsId,
    pluginName: 'Range rings',
    panel: _panel,
    bearings: bearings,
    units: units,
    pickArea: pickArea,
  );

  // ---- relative angles

  test('angle_rel_shows_port_starboard_never_true', () {
    var asked = 0;
    double? mag(double _) {
      asked++;
      return 99;
    }

    String show(double v, BearingMode m) =>
        formatQuantity(QuantityDto.angleRelDeg, v, bearings: m, magnetic: mag);
    for (final m in BearingMode.values) {
      expect(show(30, m), '30° starboard');
      expect(show(-30, m), '30° port');
      expect(show(330, m), '30° port');
      expect(show(0, m), '0° ahead');
      expect(show(180, m), '180° astern');
      expect(show(-180, m), '180° astern');
      expect(show(359.7, m), '0° ahead');
      expect(show(45.4, m), '45° starboard');
    }
    expect(asked, 0, reason: 'never converted to true or magnetic');
    expect(show(double.nan, BearingMode.both), '—');
  });

  eachVariant('angle_rel_shows_port_starboard_never_true in a panel', (
    tester,
    v,
  ) async {
    api.panels[(ringsId, _panel)] = column([
      value('a', QuantityDto.angleRelDeg, -30),
      value('b', QuantityDto.angleRelDeg, 45),
    ]);
    await pumpPage(tester, v, Scaffold(body: view(bearings: BearingMode.both)));
    expect(find.text('30° port'), findsOneWidget);
    expect(find.text('45° starboard'), findsOneWidget);
    // No "T" or "M" bearing text.
    expect(find.textContaining('°T'), findsNothing);
    expect(find.textContaining('°M'), findsNothing);
  });

  // ---- the new quantities

  test('every_new_quantity_formats_in_user_units', () {
    String f(QuantityDto q, double v, [PanelUnits u = const PanelUnits()]) =>
        formatQuantity(q, v, units: u);
    const feet = PanelUnits(height: HeightUnit.feet);
    expect(f(QuantityDto.heightM, 1.5), '1.50 m');
    expect(f(QuantityDto.heightM, 1.5, feet), '4.9 ft');
    // m/s in knots (the app's one speed unit).
    expect(f(QuantityDto.speedMps, 5.144), '10.0 kn');
    expect(f(QuantityDto.rainMmH, 2.5), '2.5 mm/h');
    expect(f(QuantityDto.percent, 45.4), '45 %');
    expect(f(QuantityDto.durationMin, 90), '1 h 30 min');
    expect(f(QuantityDto.durationMin, 45), '45 min');
    expect(f(QuantityDto.durationMin, 120), '2 h');
    expect(f(QuantityDto.volumeL, 12.5), '12.5 L');
    expect(f(QuantityDto.flowLh, 3.2), '3.2 L/h');
    // Not finite: a dash, never "NaN".
    for (final q in QuantityDto.values) {
      expect(f(q, double.infinity), '—');
    }
  });

  eachVariant('every_new_quantity_formats_in_user_units in a panel', (
    tester,
    v,
  ) async {
    api.panels[(ringsId, _panel)] = column([
      value('h', QuantityDto.heightM, 2),
      value('s', QuantityDto.speedMps, 10),
      value('r', QuantityDto.rainMmH, 1.5),
      value('p', QuantityDto.percent, 80),
      value('d', QuantityDto.durationMin, 75),
      value('v', QuantityDto.volumeL, 40),
      value('f', QuantityDto.flowLh, 6),
    ]);
    await pumpPage(
      tester,
      v,
      Scaffold(
        body: view(units: const PanelUnits(height: HeightUnit.feet)),
      ),
    );
    for (final t in [
      '6.6 ft',
      '19.4 kn',
      '1.5 mm/h',
      '80 %',
      '1 h 15 min',
      '40.0 L',
      '6.0 L/h',
    ]) {
      expect(find.text(t), findsOneWidget, reason: t);
    }
  });

  test('time_utc_shown_in_local_zone', () {
    String f(PanelUnits u) =>
        formatQuantity(QuantityDto.timeUtc, _noon.toDouble(), units: u);
    expect(f(PanelUnits(deviceOffset: _ist)), '17:30');
    expect(
      f(PanelUnits(zone: TideTimeZone.utc, deviceOffset: _ist)),
      '12:00 UTC',
    );
    // A panel has no station: the station zone is the device zone.
    expect(
      f(PanelUnits(zone: TideTimeZone.station, deviceOffset: _ist)),
      '17:30',
    );
  });

  eachVariant('time_utc_shown_in_local_zone in a panel', (tester, v) async {
    api.panels[(ringsId, _panel)] = column([
      value('t', QuantityDto.timeUtc, _noon.toDouble()),
    ]);
    await pumpPage(
      tester,
      v,
      Scaffold(
        body: view(units: PanelUnits(deviceOffset: _ist)),
      ),
    );
    expect(find.text('17:30'), findsOneWidget);
  });

  // ---- times a date cannot hold

  eachVariant('times_no_date_can_hold_show_a_dash_and_never_throw', (
    tester,
    v,
  ) async {
    const maxInt = 9223372036854775807;
    const minInt = -9223372036854775808;
    UiChartDto chart(UiAxisDto x, QuantityDto? y) => UiChartDto(
      kind: UiChartKindDto.line,
      x: x,
      y: y,
      series: const [
        UiSeriesDto(
          name: 'S',
          points: [
            UiPointDto(x: 1766000000000, y: 1766000000000),
            UiPointDto(x: 1e300, y: 1e300),
          ],
        ),
      ],
    );
    api.panels[(ringsId, _panel)] = column([
      // The new time cell, as an instant and as a number.
      node(
        'dt',
        UiKindDto.dataTable,
        columns: const ['A', 'B', 'C', 'D'],
        cells: [
          [
            time(maxInt),
            time(minInt),
            num(1e300, QuantityDto.timeUtc),
            num(1e18, QuantityDto.timeUtc),
          ],
        ],
      ),
      // The value kind with a time quantity.
      value('v1', QuantityDto.timeUtc, 1e300),
      value('v2', QuantityDto.timeUtc, 1e18),
      // Both charts, with a time on the x axis (and on the y axis).
      node('oldChart', UiKindDto.chart, chart: chart(UiAxisDto.time, null)),
      node(
        'newChart',
        UiKindDto.dataChart,
        chart: chart(UiAxisDto.time, QuantityDto.timeUtc),
      ),
      // The older date and time widget.
      UiNodeDto(
        id: 'old',
        kind: UiKindDto.dateTime,
        children: const [],
        label: 'When',
        utcMs: maxInt,
        facts: const [],
        columns: const [],
        rows: const [],
        options: const [],
        cells: const [],
        hints: const [],
        pickRows: const [],
      ),
    ]);
    await pumpPage(
      tester,
      v,
      Scaffold(body: view()),
      view: const Size(900, 900),
    );
    expect(tester.takeException(), isNull);
    // Every time that cannot be shown is a dash.
    expect(find.text('—'), findsAtLeastNWidgets(6));
    expect(
      find.descendant(
        of: find.byKey(const Key('panelDate_old')),
        matching: find.text('—'),
      ),
      findsOneWidget,
    );
  });

  // The date picker opens on any time the host lets through (1970 to 9999)
  // and on one it does not, without tripping a range assert.
  for (final (name, ms) in [
    ('1985', 473385600000),
    ('1970', 0),
    ('the last ms of 9999', 253402300799999),
    ('i64 max', 9223372036854775807),
  ]) {
    eachVariant('the date picker opens on $name', (tester, v) async {
      api.panels[(ringsId, _panel)] = column([
        UiNodeDto(
          id: 'old',
          kind: UiKindDto.dateTime,
          children: const [],
          label: 'When',
          utcMs: ms,
          facts: const [],
          columns: const [],
          rows: const [],
          options: const [],
          cells: const [],
          hints: const [],
          pickRows: const [],
        ),
      ]);
      await pumpPage(tester, v, Scaffold(body: view()));
      await tester.tap(find.byKey(const Key('panelDate_old')));
      await tester.pumpAndSettle();
      expect(find.byType(DatePickerDialog), findsOneWidget);
      expect(tester.takeException(), isNull);
    });
  }

  test('the time formatters give a dash for what a date cannot hold', () {
    const u = PanelUnits();
    for (final bad in [
      9223372036854775807,
      -9223372036854775808,
      PanelUnits.maxMs + 1,
    ]) {
      expect(u.dateTime(bad), '—');
      expect(u.timeOfDay(bad), '—');
    }
    for (final bad in [
      1e300,
      -1e300,
      double.nan,
      double.infinity,
      double.negativeInfinity,
    ]) {
      expect(u.timeOfDayOf(bad), '—');
    }
    // The edge of what Dart can hold still works.
    expect(u.dateTime(0), isNot('—'));
    expect(u.timeOfDay(PanelUnits.maxMs), isNot('—'));
    expect(formatQuantity(QuantityDto.timeUtc, 1e300, units: u), '—');
  });

  // ---- data table

  eachVariant('data_table_cells_use_user_units_position_format_and_time_zone', (
    tester,
    v,
  ) async {
    api.panels[(ringsId, _panel)] = column([
      node(
        'dt',
        UiKindDto.dataTable,
        columns: const ['Wind', 'Wave', 'Time', 'Place', 'Note'],
        cells: [
          [
            num(5.144, QuantityDto.speedMps),
            num(2, QuantityDto.heightM),
            time(_noon),
            where(18.5, 72.5),
            words('Squall'),
          ],
          [
            num(30, QuantityDto.angleRelDeg),
            num(45, QuantityDto.percent),
            num(_noon.toDouble(), QuantityDto.timeUtc),
            where(-1, -179.5),
            words('Calm'),
          ],
        ],
      ),
    ]);
    await pumpPage(
      tester,
      v,
      Scaffold(
        body: view(
          units: PanelUnits(height: HeightUnit.feet, deviceOffset: _ist),
        ),
      ),
      view: const Size(900, 700),
    );
    for (final t in [
      'Wind',
      '10.0 kn',
      '6.6 ft',
      '2026-12-23 17:30',
      '18°30.00′\u00a0N 072°30.00′\u00a0E',
      'Squall',
      '30° starboard',
      '45 %',
      '17:30',
      '01°00.00′\u00a0S 179°30.00′\u00a0W',
      'Calm',
    ]) {
      expect(find.text(t), findsWidgets, reason: t);
    }
    expect(tester.takeException(), isNull);
    await expectNoWhite(tester, v);
  });

  eachVariant('the data table shows its time in UTC when the user chose it', (
    tester,
    v,
  ) async {
    api.panels[(ringsId, _panel)] = column([
      node(
        'dt',
        UiKindDto.dataTable,
        columns: const ['When'],
        cells: [
          [time(_noon)],
        ],
      ),
    ]);
    await pumpPage(
      tester,
      v,
      Scaffold(
        body: view(
          units: PanelUnits(zone: TideTimeZone.utc, deviceOffset: _ist),
        ),
      ),
    );
    expect(find.text('2026-12-23 12:00 UTC'), findsOneWidget);
  });

  eachVariant('the data table shows 500 rows and counts the rest', (
    tester,
    v,
  ) async {
    api.panels[(ringsId, _panel)] = column([
      node(
        'dt',
        UiKindDto.dataTable,
        columns: const ['n'],
        cells: [
          for (var i = 0; i < 502; i++) [words('r$i')],
        ],
      ),
    ]);
    await pumpPage(tester, v, Scaffold(body: view()));
    expect(find.text('2 more rows'), findsOneWidget);
  });

  // ---- data chart

  UiNodeDto dataChart(QuantityDto y) => node(
    'c',
    UiKindDto.dataChart,
    chart: UiChartDto(
      kind: UiChartKindDto.line,
      x: UiAxisDto.time,
      y: y,
      series: const [
        UiSeriesDto(
          name: 'Tide',
          points: [
            UiPointDto(x: 1766000000000, y: 1),
            UiPointDto(x: 1766003600000, y: 3),
          ],
        ),
      ],
    ),
  );

  eachVariant('data_chart_y_axis_shows_its_quantity', (tester, v) async {
    api.panels[(ringsId, _panel)] = column([dataChart(QuantityDto.heightM)]);
    await pumpPage(
      tester,
      v,
      Scaffold(
        body: view(units: const PanelUnits(height: HeightUnit.feet)),
      ),
    );
    expect(find.byKey(const Key('chartYMax_c')), findsOneWidget);
    expect(
      tester.widget<Text>(find.byKey(const Key('chartYMax_c'))).data,
      '9.8 ft',
    );
    expect(
      tester.widget<Text>(find.byKey(const Key('chartYMin_c'))).data,
      '3.3 ft',
    );
    expect(find.text('Tide'), findsOneWidget);
  });

  eachVariant('a plain chart has no y labels', (tester, v) async {
    api.panels[(ringsId, _panel)] = column([
      node(
        'c',
        UiKindDto.chart,
        chart: const UiChartDto(
          kind: UiChartKindDto.line,
          x: UiAxisDto.time,
          series: [
            UiSeriesDto(name: 'Wind', points: [UiPointDto(x: 0, y: 1)]),
          ],
        ),
      ),
    ]);
    await pumpPage(tester, v, Scaffold(body: view()));
    expect(find.byKey(const Key('chartYMax_c')), findsNothing);
  });

  // ---- area picker

  GeoBoxDto? lastArea() {
    final a = api.uiActions.last.action;
    expect(a.kind, UiActionKind.setArea);
    return a.area;
  }

  Future<void> typeCorners(
    WidgetTester tester, {
    required String south,
    required String north,
    required String west,
    required String east,
  }) async {
    await tester.tap(find.byKey(const Key('areaTypeButton_a')));
    await tester.pumpAndSettle();
    await tester.enterText(find.byKey(const Key('areaSouth_a')), south);
    await tester.enterText(find.byKey(const Key('areaNorth_a')), north);
    await tester.enterText(find.byKey(const Key('areaWest_a')), west);
    await tester.enterText(find.byKey(const Key('areaEast_a')), east);
    await tester.tap(find.byKey(const Key('areaApply_a')));
    await tester.pumpAndSettle();
  }

  UiNodeDto areaPanel([GeoBoxDto? at]) =>
      column([node('a', UiKindDto.area, label: 'Routing area', area: at)]);

  eachVariant('area_picker_sets_box_in_both_sizes', (tester, v) async {
    api.panels[(ringsId, _panel)] = areaPanel();
    GeoBoxDto? offered;
    await pumpPage(
      tester,
      v,
      Scaffold(
        body: view(
          pickArea: (initial) async {
            offered = initial;
            return const GeoBoxDto(south: 10, west: -5, north: 12, east: -3);
          },
        ),
      ),
    );
    expect(find.text('Routing area'), findsOneWidget);
    expect(find.text('Not set'), findsOneWidget);
    expectFloor(tester, v.floor, 'area picker ${v.name}');
    await expectNoWhite(tester, v);

    // Draw on the chart: the chart's answer goes to the plugin.
    await tester.tap(find.byKey(const Key('areaDraw_a')));
    await tester.pumpAndSettle();
    expect(offered, isNull);
    expect(
      lastArea(),
      const GeoBoxDto(south: 10, west: -5, north: 12, east: -3),
    );

    // Type the corners.
    await typeCorners(
      tester,
      south: '50.5',
      north: '51',
      west: '-5,25',
      east: '-3',
    );
    expect(
      lastArea(),
      const GeoBoxDto(south: 50.5, west: -5.25, north: 51, east: -3),
    );
    expect(tester.takeException(), isNull);
    expectFloor(tester, v.floor, 'area picker typing ${v.name}');
    await expectNoWhite(tester, v);
  });

  eachVariant('the chart gets the box the plugin already has', (
    tester,
    v,
  ) async {
    const at = GeoBoxDto(south: 1, west: 2, north: 3, east: 4);
    api.panels[(ringsId, _panel)] = areaPanel(at);
    GeoBoxDto? offered;
    await pumpPage(
      tester,
      v,
      Scaffold(
        body: view(
          pickArea: (initial) async {
            offered = initial;
            return null; // the person cancelled
          },
        ),
      ),
    );
    expect(find.text('Not set'), findsNothing);
    await tester.tap(find.byKey(const Key('areaDraw_a')));
    await tester.pumpAndSettle();
    expect(offered, at);
    expect(api.uiActions, isEmpty, reason: 'cancel sends nothing');
  });

  eachVariant('area_picker_crossing_180', (tester, v) async {
    api.panels[(ringsId, _panel)] = areaPanel();
    await pumpPage(tester, v, Scaffold(body: view()));
    // No chart to draw on: only typing.
    expect(find.byKey(const Key('areaDraw_a')), findsNothing);
    await typeCorners(
      tester,
      south: '-1',
      north: '1',
      west: '179',
      east: '-179',
    );
    expect(
      lastArea(),
      const GeoBoxDto(south: -1, west: 179, north: 1, east: -179),
    );
    // Over the globe, or south above north, is not sent.
    final n = api.uiActions.length;
    for (final bad in [
      ('0', '1', '181', '2'),
      ('0', '91', '1', '2'),
      ('3', '1', '1', '2'),
      ('x', '1', '1', '2'),
    ]) {
      await typeCorners(
        tester,
        south: bad.$1,
        north: bad.$2,
        west: bad.$3,
        east: bad.$4,
      );
      expect(find.byKey(const Key('areaError_a')), findsOneWidget);
    }
    expect(api.uiActions.length, n);
  });

  test('area_picker_crossing_180 on the chart', () {
    // Two corners dragged either side of 180: the box crosses it.
    final e = AreaEdit.fromBox(
      const GeoBoxDto(south: -1, west: 179, north: 1, east: -179),
    );
    expect(e.corner(0).lon, 179);
    expect(e.corner(1).lon, 181, reason: 'kept unwrapped while drawing');
    expect(e.box, const GeoBoxDto(south: -1, west: 179, north: 1, east: -179));
    e.moveCorner(1, const LatLonDto(lat: 2, lon: 185));
    expect(e.box, const GeoBoxDto(south: -1, west: 179, north: 2, east: -175));
    // Either corner may be the left one.
    e.moveCorner(0, const LatLonDto(lat: 3, lon: 190));
    expect(e.box.south, 2);
    expect(e.box.north, 3);
    expect(e.box.west, -175);
    expect(e.box.east, -170);
    // An ordinary box.
    final n = AreaEdit.fromBox(
      const GeoBoxDto(south: 10, west: -5, north: 12, east: -3),
    );
    expect(n.box, const GeoBoxDto(south: 10, west: -5, north: 12, east: -3));
    expect(wrapLon(-181), 179);
    expect(wrapLon(540), -180);
    expect(wrapLon(180), 180);
  });

  eachVariant('the chart bar for drawing an area has big buttons', (
    tester,
    v,
  ) async {
    var done = 0, cancel = 0;
    final edit = AreaEdit.fromBox(
      const GeoBoxDto(south: 10, west: -5, north: 12, east: -3),
    );
    await pumpPage(
      tester,
      v,
      Scaffold(
        body: const SizedBox(),
        bottomNavigationBar: AreaEditBar(
          edit: edit,
          onDone: () => done++,
          onCancel: () => cancel++,
        ),
      ),
    );
    expect(find.byKey(const Key('areaEditCorners')), findsOneWidget);
    expectFloor(tester, v.floor, 'area bar ${v.name}');
    await expectNoWhite(tester, v);
    await tester.tap(find.byKey(const Key('areaDoneButton')));
    await tester.tap(find.byKey(const Key('areaCancelButton')));
    expect((done, cancel), (1, 1));
  });

  // ---- everything together, Night

  eachVariant('Night: no white for the area picker, data table and chart', (
    tester,
    v,
  ) async {
    api.panels[(ringsId, _panel)] = column([
      node(
        'a',
        UiKindDto.area,
        label: 'Routing area',
        area: const GeoBoxDto(south: 1, west: 2, north: 3, east: 4),
      ),
      node(
        'dt',
        UiKindDto.dataTable,
        columns: const ['A', 'B'],
        cells: [
          [num(1, QuantityDto.speedMps), time(_noon)],
        ],
      ),
      dataChart(QuantityDto.heightM),
    ]);
    await pumpPage(
      tester,
      v,
      Scaffold(body: view(pickArea: (_) async => null)),
      view: const Size(420, 1400),
    );
    expect(tester.takeException(), isNull);
    expectFloor(tester, v.floor, 'new widgets ${v.name}');
    await expectNoWhite(tester, v);
  });

  test('typing corners accepts a comma and refuses what is not a number', () {
    expect(parseDegrees('5,5'), 5.5);
    expect(parseDegrees(' -3.25 '), -3.25);
    expect(parseDegrees(''), isNull);
    expect(parseDegrees('abc'), isNull);
    expect(parseDegrees('NaN'), isNull);
    expect(parseDegrees('1e400'), isNull);
    expect(areaProblem(10, 11, -5, -3), isNull);
    expect(areaProblem(-1, 1, 179, -179), isNull);
    expect(areaProblem(3, 1, 0, 1), isNotNull);
    expect(areaProblem(0, 91, 0, 1), isNotNull);
    expect(areaProblem(0, 1, -181, 1), isNotNull);
  });
}
