// SPDX-License-Identifier: GPL-3.0-or-later

// The forecast rows under Layers (weather plan, Task B5): a switch, a name
// and one line; the ▾ button opens the look, a legend and the source.

import 'package:dhruva/engine/engine_api.dart';
import 'package:dhruva/map/chart_sheet.dart';
import 'package:dhruva/plugins/field_layer_row.dart';
import 'package:dhruva/plugins/time_bar.dart';
import 'package:dhruva/settings/ui_prefs.dart';
import 'package:dhruva/theme.dart';
import 'package:dhruva/tides/tide_prefs.dart';
import 'package:flutter_rust_bridge/flutter_rust_bridge_for_generated.dart'
    show Int64List;
import 'package:flutter_map/flutter_map.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:latlong2/latlong.dart';
import 'package:material_ui/material_ui.dart';

import 'package:dhruva_fakes/fake_engine_api.dart';

import '../plugin_ui_support.dart';
import 'weather_support.dart' as w;

void main() {
  late FakeEngineApi api;

  setUp(() => api = w.forecastApi());
  tearDown(() => api.close());

  Widget row(
    FieldLayerDto l, {
    int? chartMs,
    ColourModeDto mode = ColourModeDto.day,
    void Function(bool, FieldLookDto)? onChanged,
  }) => SingleChildScrollView(
    child: FieldLayerRow(
      api: api,
      layer: l,
      pluginName: 'Weather plugin',
      chartMs: chartMs ?? w.nowMs,
      nowMs: w.nowMs,
      units: w.units,
      mode: mode,
      onChanged: onChanged ?? (_, _) {},
    ),
  );

  Future<void> pumpRow(
    WidgetTester tester,
    Variant v,
    FieldLayerDto l, {
    int? chartMs,
    void Function(bool, FieldLookDto)? onChanged,
  }) => pumpPage(
    tester,
    v,
    Scaffold(
      body: row(l, chartMs: chartMs, mode: v.mode, onChanged: onChanged),
    ),
  );

  group('a closed row', () {
    eachVariant('field_row_shows_source_and_age', (tester, v) async {
      await pumpRow(tester, v, w.windLayer());
      expect(find.text('Wind · GFS 0.25°'), findsOneWidget);
      expect(find.text('run 06Z, 8 h ago'), findsOneWidget);
      // The source and licence wait behind the ▾ button: two levels.
      expect(find.textContaining('US government work'), findsNothing);
      await tester.tap(find.byKey(Key('fieldOpen_${w.windLayer().id}')));
      await tester.pump();
      expect(
        find.text('GFS 0.25° · NOAA · US government work'),
        findsOneWidget,
      );
      expect(find.text('Weather plugin'), findsOneWidget);
      // The looks of a wind field, the chosen one marked.
      for (final name in ['Barbs', 'Shading', 'Arrows', 'Numbers']) {
        expect(find.text(name), findsOneWidget, reason: name);
      }
    });

    eachVariant('no_forecast_text_outside_range', (tester, v) async {
      // A 24 h forecast from the run; the chart is on Thu 18:00.
      final thursday = DateTime.utc(2026, 12, 31, 18).millisecondsSinceEpoch;
      await pumpRow(tester, v, w.windLayer(hours: 24), chartMs: thursday);
      expect(find.text('No forecast for Thu 18:00'), findsOneWidget);
      final theme = Theme.of(tester.element(find.byType(FieldLayerRow)));
      final style = tester
          .widget<Text>(find.byKey(Key('fieldStatus_${w.windLayer().id}')))
          .style!;
      expect(style.color, theme.extension<DhruvaColors>()!.warning);
    });

    testWidgets('an off row says nothing about the range', (tester) async {
      await pumpRow(
        tester,
        const Variant(UiDensity.comfortable, false, ColourModeDto.day),
        w.windLayer(on: false, hours: 24),
        chartMs: w.nowMs + 100 * w.hourMs,
      );
      expect(find.textContaining('No forecast'), findsNothing);
      expect(find.text('run 06Z, 8 h ago'), findsOneWidget);
    });

    testWidgets('caution when the run is old or the step is far', (
      tester,
    ) async {
      const v = Variant(UiDensity.comfortable, false, ColourModeDto.day);
      // A run 30 h old.
      final old = w.windLayer(run: w.nowMs - 30 * w.hourMs);
      await pumpRow(tester, v, old);
      expect(find.text('run 08Z, 30 h ago · old'), findsOneWidget);
      // Steps 6 h apart, the chart time in the middle (3 h from each: not
      // far) and 3.5 h from a step (far).
      final sparse = FieldLayerDto(
        id: 'x',
        plugin: 'p',
        quantity: FieldQuantityDto.pressure,
        source: 'GFS 0.25° · NOAA',
        runMs: w.runMs,
        validTimes: stepList([w.runMs, w.runMs + 12 * w.hourMs]),
        on_: true,
        look: FieldLookDto.isolines,
        looks: const [FieldLookDto.isolines],
        inRangeAtChartTime: true,
        stopped: false,
        generation: 1,
      );
      await pumpRow(tester, v, sparse, chartMs: w.runMs + 6 * w.hourMs);
      expect(
        find.text('run 06Z, 8 h ago · nearest forecast 6 h away'),
        findsOneWidget,
      );
      expect(find.text('Pressure · GFS 0.25°'), findsOneWidget);
    });

    testWidgets('a stopped plugin says so', (tester) async {
      await pumpRow(
        tester,
        const Variant(UiDensity.compact, false, ColourModeDto.day),
        w.windLayer(stopped: true),
      );
      expect(find.text('Wind · GFS 0.25° (stopped)'), findsOneWidget);
    });
  });

  group('an open row', () {
    eachVariant('shading has a legend in the given unit', (tester, v) async {
      api.fieldLegendBands = const [
        FieldLegendBandDto(lo: 0, argb: 0xFF112233),
        FieldLegendBandDto(lo: 5, argb: 0xFF445566),
        FieldLegendBandDto(lo: 10, argb: 0xFF778899),
      ];
      final l = w.windLayer(look: FieldLookDto.shading);
      await pumpRow(tester, v, l);
      await tester.tap(find.byKey(Key('fieldOpen_${l.id}')));
      await tester.pump();
      await tester.pump();
      expect(find.text('0 kn'), findsOneWidget);
      expect(find.text('5'), findsOneWidget);
      expect(find.text('10+'), findsOneWidget);
    });

    eachVariant('the look chips are tap targets, and change the look', (
      tester,
      v,
    ) async {
      final calls = <(bool, FieldLookDto)>[];
      final l = w.windLayer();
      await pumpRow(
        tester,
        v,
        l,
        onChanged: (on, look) => calls.add((on, look)),
      );
      await tester.tap(find.byKey(Key('fieldOpen_${l.id}')));
      await tester.pump();
      expectFloor(tester, v.floor, v.name);
      await tester.tap(find.byKey(Key('fieldLook_${l.id}_arrows')));
      expect(calls, [(true, FieldLookDto.arrows)]);
      await tester.tap(find.byKey(Key('fieldRow_${l.id}')));
      expect(calls.last, (false, FieldLookDto.barbs));
    });

    eachVariant('Night: no white', (tester, v) async {
      api.fieldLegendBands = const [
        FieldLegendBandDto(lo: 0, argb: 0xFF320000),
        FieldLegendBandDto(lo: 5, argb: 0xFF8C0000),
      ];
      final l = w.windLayer(look: FieldLookDto.shading);
      await pumpRow(tester, v, l, chartMs: w.nowMs + 200 * w.hourMs);
      await tester.tap(find.byKey(Key('fieldOpen_${l.id}')));
      await tester.pump();
      await tester.pump();
      await expectNoWhite(tester, v);
    });
  });

  group('under Layers', () {
    late ChartTimeController time;

    Future<void> pumpPanel(WidgetTester tester) async {
      time = ChartTimeController(api: api, nowMs: () => w.nowMs);
      addTearDown(time.dispose);
      tester.view.physicalSize = const Size(800, 1200);
      tester.view.devicePixelRatio = 1;
      addTearDown(tester.view.reset);
      final camera = ValueNotifier(
        MapCamera(
          crs: const Epsg3857(),
          center: const LatLng(15, 73.8),
          zoom: 10,
          rotation: 0,
          nonRotatedSize: const Size(1, 1),
          bounds: LatLngBounds(const LatLng(14, 73), const LatLng(16, 74)),
        ),
      );
      addTearDown(camera.dispose);
      await tester.pumpWidget(
        MaterialApp(
          theme: DhruvaTheme.of(ColourModeDto.day),
          home: Scaffold(
            body: ChartsPanel(
              api: api,
              active: null,
              camera: camera,
              tidePrefs: TidePrefsController(),
              chartTime: time,
              onGroup: (_) {},
            ),
          ),
        ),
      );
      await tester.pump(const Duration(milliseconds: 100));
    }

    testWidgets(
      'a switch is read back without an engine event and starts the bar',
      (tester) async {
        api.fieldLayerList = [w.windLayer(on: false)];
        await pumpPanel(tester);
        final id = api.fieldLayerList.single.id;
        expect(find.text('Wind · GFS 0.25°'), findsOneWidget);
        expect(time.visible, isFalse);
        await tester.tap(find.byKey(Key('fieldSwitch_$id')));
        await tester.pump(const Duration(milliseconds: 100));
        // The fake sends no event, as the engine does not.
        expect(api.fieldLayerList.single.on_, isTrue);
        expect(
          tester.widget<Switch>(find.byKey(Key('fieldSwitch_$id'))).value,
          isTrue,
        );
        expect(time.visible, isTrue, reason: 'the bar reads the layers again');
        expect(time.steps, isNotEmpty);
      },
    );
  });
}

Int64List stepList(List<int> v) => Int64List.fromList(v);
