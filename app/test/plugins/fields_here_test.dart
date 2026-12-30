// SPDX-License-Identifier: GPL-3.0-or-later

// What a tap reads from fields: lines above the chart objects in
// the sheet a tap opens, in knots, hPa, metres and mm/h, ending in one line
// with the model, the run and the time.

import 'dart:math' as math;

import 'package:dhruva/app.dart';
import 'package:dhruva/engine/engine_api.dart';
import 'package:dhruva/map/chart_objects_sheet.dart';
import 'package:dhruva/plugins/panel_units.dart';
import 'package:dhruva/plugins/field_format.dart';
import 'package:dhruva/settings/ui_prefs.dart';
import 'package:dhruva/tides/tide_prefs.dart';
import 'package:flutter_map/flutter_map.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';

import 'package:dhruva_fakes/fake_engine_api.dart';

import '../fakes/test_view.dart';
import '../plugin_ui_support.dart';
import 'weather_support.dart' as w;

/// Wed 2026-12-30 02:00 UTC, 8 h after the 18Z run of Tue.
final _valid = DateTime.utc(2026, 12, 30, 2).millisecondsSinceEpoch;
final _run = DateTime.utc(2026, 12, 29, 18).millisecondsSinceEpoch;
const _kn = 1852 / 3600;

/// A wind of [kn] knots from [fromDeg].
PointValueDto wind(
  double kn,
  double fromDeg, {
  String source = 'GFS 0.25° · NOAA',
}) {
  final rad = fromDeg * math.pi / 180;
  return _v(
    FieldQuantityDto.wind,
    -kn * _kn * math.sin(rad),
    b: -kn * _kn * math.cos(rad),
    vector: true,
    source: source,
  );
}

PointValueDto _v(
  FieldQuantityDto q,
  double a, {
  double b = 0,
  bool vector = false,
  String source = 'GFS 0.25° · NOAA',
}) => PointValueDto(
  plugin: 'org.example.buoys',
  quantity: q,
  vector: vector,
  a: a,
  b: b,
  source: source,
  runMs: _run,
  validMs: _valid,
  stepOffsetH: 8,
);

final _sailing = [
  wind(18, 240),
  _v(FieldQuantityDto.gust, 26 * _kn),
  _v(FieldQuantityDto.pressure, 100900),
  _v(FieldQuantityDto.waveHeight, 1.8),
  _v(FieldQuantityDto.waveDirection, 255),
  _v(FieldQuantityDto.wavePeriod, 7),
  _v(FieldQuantityDto.rain, 0.4 / 3600),
];

const _cell = CellSummaryDto(
  name: 'US5NY1BE',
  edition: 3,
  update: 2,
  issueDate: '20260101',
  scale: 22000,
);

const _buoy = ChartObjectDto(
  classAcronym: 'BOYLAT',
  className: 'Lateral buoy',
  name: 'Gong 4',
  prim: 'point',
  attributes: [],
);

/// The one block of one plugin's values.
FieldBlock one(List<PointValueDto> v, PanelUnits u) => fieldBlocks(v, u).single;

void main() {
  late FakeEngineApi api;
  setUp(() => api = w.forecastApi());
  tearDown(() => api.close());

  group('the lines', () {
    test('values_here_in_knots_and_hpa', () {
      final b = one(_sailing, w.units);
      String of(String label) =>
          b.lines.singleWhere((l) => l.label == label).value;
      expect(of('Wind'), '18 kn from 240°');
      expect(of('Gust'), '26 kn');
      expect(of('Pressure'), '1009 hPa');
      expect(of('Waves'), '1.8 m from 255°, 7 s');
      expect(of('Rain'), '0.4 mm/h');
      expect(
        [for (final l in b.lines) l.label],
        ['Wind', 'Gust', 'Pressure', 'Waves', 'Rain'],
      );
      expect(b.footers, ['GFS 0.25°, run 18Z, +8 h · Wed 02:00']);
    });

    test('a current is where it goes, in knots', () {
      // 1.5 kn going east.
      final b = one([
        _v(FieldQuantityDto.current, 1.5 * _kn, b: 0, vector: true),
      ], w.units);
      expect(b.lines.single.value, '1.5 kn to 090°');
    });

    test('waves follow the height unit, directions stay true', () {
      final b = one([
        _v(FieldQuantityDto.waveHeight, 2.0),
      ], const PanelUnits(height: HeightUnit.feet, deviceOffset: _zero));
      expect(b.lines.single.value, '6.6 ft');
    });

    test('two models for one thing give a line each, with the model', () {
      final b = one([
        wind(18, 240),
        wind(20, 250, source: 'ECMWF IFS 0.25° · ECMWF'),
        _v(FieldQuantityDto.pressure, 100900),
      ], w.units);
      expect(
        [for (final l in b.lines) '${l.label}|${l.value}'],
        [
          'Wind (GFS 0.25°)|18 kn from 240°',
          'Wind (ECMWF IFS 0.25°)|20 kn from 250°',
          'Pressure|1009 hPa',
        ],
      );
      expect(b.footers, hasLength(2));
    });

    test('a calm has no direction', () {
      String wind1(PointValueDto v) => one([v], w.units).lines.single.value;
      // u and v both -0: atan2 would say 180°.
      expect(
        wind1(_v(FieldQuantityDto.wind, -0.0, b: -0.0, vector: true)),
        'calm',
      );
      expect(wind1(wind(0.4, 90)), 'calm');
      expect(wind1(wind(0.6, 90)), '1 kn from 090°');
      // A current too slow to show has no direction either.
      expect(
        one([
          _v(FieldQuantityDto.current, -0.0, b: -0.0, vector: true),
        ], w.units).lines.single.value,
        '0 kn',
      );
    });

    test('waves with no height still say from', () {
      final b = one([
        _v(FieldQuantityDto.waveDirection, 255),
        _v(FieldQuantityDto.wavePeriod, 7),
      ], w.units);
      expect(b.lines.single.value, 'from 255°, 7 s');
    });

    test('nothing at the point leaves the block empty', () {
      expect(fieldBlocks(const [], w.units).isEmpty, isTrue);
    });

    test('an hour fraction shows one decimal and the sign', () {
      final b = one([
        PointValueDto(
          plugin: 'org.example.buoys',
          quantity: FieldQuantityDto.pressure,
          vector: false,
          a: 100000,
          b: 0,
          source: 'GFS 0.25° · NOAA',
          runMs: _run,
          validMs: _valid,
          stepOffsetH: 1.3,
        ),
      ], w.units);
      expect(b.footers.single, contains('+1.3 h'));
    });
  });

  group('the sheet', () {
    Future<void> show(
      WidgetTester tester,
      Variant v, {
      CellSummaryDto? cell = _cell,
      List<ChartObjectDto> objects = const [_buoy],
      required List<PointValueDto> weather,
      Size view = phone,
    }) async {
      await pumpPage(
        tester,
        v,
        Builder(
          builder: (context) => Scaffold(
            body: Center(
              child: TextButton(
                onPressed: () => showChartObjectsSheet(
                  context,
                  ObjectsAtDto(
                    cell: cell,
                    objects: objects,
                    main: objects.isEmpty ? null : 0,
                  ),
                  fields: [
                    for (final b in fieldBlocks(weather, w.units)) ('Buoys', b),
                  ],
                ),
                child: const Text('open'),
              ),
            ),
          ),
        ),
        view: view,
      );
      await tester.tap(find.text('open'));
      await tester.pumpAndSettle();
    }

    eachVariant('the values sit under the object, under the plugin\'s name', (
      tester,
      v,
    ) async {
      await show(tester, v, weather: _sailing, view: const Size(500, 1800));
      expect(find.text('Buoys'), findsOneWidget);
      expect(find.text('18 kn from 240°'), findsOneWidget);
      expect(find.text('1009 hPa'), findsOneWidget);
      expect(find.text('GFS 0.25°, run 18Z, +8 h · Wed 02:00'), findsOneWidget);
      final weather = tester.getRect(
        find.byKey(const Key('fieldsHere_org.example.buoys')),
      );
      final title = tester.getRect(find.text('Gong 4'));
      expect(title.bottom, lessThanOrEqualTo(weather.top));
      final details = tester.getRect(find.text('Details'));
      expect(weather.bottom, lessThanOrEqualTo(details.top));
      final footer = tester.getRect(find.byKey(const Key('fieldsFooter')));
      final lastLine = tester.getRect(find.byKey(const Key('fieldValue_Rain')));
      expect(footer.top, greaterThanOrEqualTo(lastLine.bottom));
    });

    eachVariant('Night: no white', (tester, v) async {
      await show(tester, v, weather: _sailing);
      await expectNoWhite(tester, v);
    });

    testWidgets('no weather: no block, as ever', (tester) async {
      await show(
        tester,
        const Variant(UiDensity.compact, false, ColourModeDto.day),
        weather: const [],
      );
      expect(find.text('Buoys'), findsNothing);
      expect(find.text('Gong 4'), findsOneWidget);
    });

    testWidgets('weather with no chart objects still gets a sheet', (
      tester,
    ) async {
      await show(
        tester,
        const Variant(UiDensity.comfortable, false, ColourModeDto.day),
        cell: null,
        objects: const [],
        weather: _sailing,
      );
      expect(find.text('Buoys'), findsOneWidget);
      expect(find.text('Details'), findsNothing);
    });
  });

  group('a tap on the chart', () {
    testWidgets('asks for the values at the point and shows them', (
      tester,
    ) async {
      await installInto(
        api,
        offerOf(
          manifest: manifestOf(id: 'org.example.buoys', name: 'Buoys'),
        ),
      );
      api.pointValues = _sailing;
      api.objectsAtResult = const ObjectsAtDto(
        cell: _cell,
        objects: [_buoy],
        main: 0,
        onObject: true,
      );
      tester.view.physicalSize = const Size(800, 1200);
      tester.view.devicePixelRatio = 1;
      addTearDown(tester.view.reset);
      await tester.pumpWidget(
        DhruvaApp(
          initialChartView: testView,
          api: api,
          initialSize: UiSize.comfortable,
        ),
      );
      await tester.pump(const Duration(milliseconds: 100));
      await tester.tapAt(tester.getCenter(find.byType(FlutterMap)));
      await tester.pump(const Duration(milliseconds: 500));
      expect(api.fieldsAsked, hasLength(1));
      expect(find.text('Buoys'), findsOneWidget);
      expect(find.text('Gong 4'), findsOneWidget);
    });

    testWidgets('a failed read leaves the block out and the objects stay', (
      tester,
    ) async {
      api.fieldsError = StateError('no weather');
      api.objectsAtResult = const ObjectsAtDto(
        cell: _cell,
        objects: [_buoy],
        main: 0,
        onObject: true,
      );
      tester.view.physicalSize = const Size(800, 1200);
      tester.view.devicePixelRatio = 1;
      addTearDown(tester.view.reset);
      await tester.pumpWidget(
        DhruvaApp(
          initialChartView: testView,
          api: api,
          initialSize: UiSize.comfortable,
        ),
      );
      await tester.pump(const Duration(milliseconds: 100));
      await tester.tapAt(tester.getCenter(find.byType(FlutterMap)));
      await tester.pump(const Duration(milliseconds: 500));
      expect(find.text('Buoys'), findsNothing);
      expect(find.text('Gong 4'), findsOneWidget);
    });
  });
}

Duration _zero(DateTime _) => Duration.zero;
