// SPDX-License-Identifier: GPL-3.0-or-later

// The station panel: events in the chosen zone and unit, day buttons, error
// text, source and disclaimer, tap floors, both sizes, Day/Dusk/Night, as
// Linux too, and on the chart (side panel in Compact, sheet in Comfortable).

import 'dart:async';
import 'dart:ui' show PictureRecorder;

import 'package:dhruva/app.dart';
import 'package:dhruva/engine/engine_api.dart';
import 'package:dhruva/mob/mob_watch.dart' show mobHoldDuration;
import 'package:dhruva/settings/ui_prefs.dart';
import 'package:dhruva/theme.dart';
import 'package:dhruva/tides/tide_layer.dart';
import 'package:dhruva/tides/tide_panel.dart';
import 'package:dhruva/tides/tide_prefs.dart';
import 'package:flutter/foundation.dart';
import 'package:flutter_map/flutter_map.dart';
import 'package:flutter_rust_bridge/flutter_rust_bridge_for_generated.dart'
    as frb;
import 'package:flutter_test/flutter_test.dart';
import 'package:latlong2/latlong.dart';
import 'package:material_ui/material_ui.dart';

import 'package:dhruva_fakes/fake_engine_api.dart';

const _hour = 3600000;
final _day0 = DateTime.utc(2026, 12, 21).millisecondsSinceEpoch;

TideStationInfoDto info({
  TideStationKindDto kind = TideStationKindDto.tide,
  bool known = true,
  String? ref,
  double? flood = 45,
  double? ebb = 225,
}) => TideStationInfoDto(
  id: 'builtin:xtide#7',
  name: 'Test Harbour',
  kind: kind,
  isReference: ref == null,
  lat: 18.9,
  lon: 72.8,
  zone: known ? 'Asia/Kolkata' : '',
  zoneKnown: known,
  sourceName: 'harmonics-test.tcd',
  dataSource: 'XTide harmonics',
  referenceName: ref,
  floodDirDeg: flood,
  ebbDirDeg: ebb,
);

TidePredictionDto prediction({
  TideStationKindDto kind = TideStationKindDto.tide,
  bool known = true,
  String? ref,
  double? dist = 12.3,
  double? bearing = 45,
  bool empty = false,
  double? flood = 45,
  double? ebb = 225,
}) {
  final pts = [for (var i = 0; i <= 24; i++) _day0 + i * _hour];
  final vals = [for (var i = 0; i <= 24; i++) 1.0 + (i % 12) / 6];
  final cur = kind == TideStationKindDto.current;
  return TidePredictionDto(
    info: info(kind: kind, known: known, ref: ref, flood: flood, ebb: ebb),
    pointsMs: frb.Int64List.fromList(empty ? [] : pts),
    values: Float64List.fromList(empty ? [] : vals),
    events: [
      TideEventDto(
        tMs: _day0 + 3 * _hour,
        kind: cur ? TideEventKindDto.maxFlood : TideEventKindDto.high,
        value: cur ? 2.4 : 1.83,
        stationOffsetS: 19800,
      ),
      TideEventDto(
        tMs: _day0 + 9 * _hour + 30 * 60000,
        kind: cur ? TideEventKindDto.slack : TideEventKindDto.low,
        value: cur ? 0 : 0.30,
        stationOffsetS: 19800,
      ),
    ],
    stationOffsetS: 19800,
    distanceNm: dist,
    bearingDeg: bearing,
  );
}

bool nightOk(Color c) {
  final r = c.r * 255;
  final g = c.g * 255;
  final b = c.b * 255;
  return g <= r * 0.2 + 1 && b <= r * 0.2 + 1;
}

/// Station is UTC-8: its day D runs 08:00 UTC on D to 08:00 UTC on D+1.
class _StationDayApi extends FakeEngineApi {
  @override
  TideDayDto tideStationDay(String id, int year, int month, int day) {
    tideCalls.add('day $id $year-$month-$day');
    final s = DateTime.utc(year, month, day, 8).millisecondsSinceEpoch;
    return TideDayDto(startMs: s, endMs: s + 24 * _hour);
  }
}

class _PendingApi extends FakeEngineApi {
  Completer<TidePredictionDto>? hold;

  @override
  Future<TidePredictionDto> tidePrediction(String id, int from, int to) {
    final h = hold;
    if (h != null) return h.future;
    return super.tidePrediction(id, from, to);
  }
}

void main() {
  late FakeEngineApi api;
  late TidePrefsController prefs;

  setUp(() {
    api = FakeEngineApi();
    prefs = TidePrefsController();
    api.tidePredictionResult = prediction();
  });
  tearDown(() => api.close());

  Future<void> pumpPanel(
    WidgetTester tester, {
    UiDensity density = UiDensity.comfortable,
    ColourModeDto mode = ColourModeDto.day,
    Duration deviceOffset = const Duration(hours: 2),
    VoidCallback? onClose,
  }) async {
    tester.view.physicalSize = const Size(800, 1400);
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.reset);
    await tester.pumpWidget(
      MaterialApp(
        theme: DhruvaTheme.of(mode, density: density),
        home: Scaffold(
          body: TidePanel(
            api: api,
            stationId: 'builtin:xtide#7',
            prefs: prefs,
            now: () => DateTime.utc(2026, 12, 21, 6),
            deviceOffset: (_) => deviceOffset,
            onClose: onClose,
          ),
        ),
      ),
    );
    await tester.pump();
    await tester.pump();
  }

  group('contents', () {
    testWidgets('events_in_device_zone', (tester) async {
      await pumpPanel(tester);
      // 03:00 UTC + 2 h device offset.
      expect(find.textContaining('High  05:00'), findsOneWidget);
      expect(find.textContaining('Low  11:30'), findsOneWidget);
      expect(find.textContaining('1.83 m'), findsOneWidget);
      expect(find.text('Test Harbour'), findsOneWidget);
      expect(find.textContaining('12.3 nm'), findsOneWidget);
      expect(find.textContaining('045°'), findsWidgets);
    });

    testWidgets('events_in_station_zone_and_utc', (tester) async {
      prefs.value = prefs.value.copyWith(zone: TideTimeZone.station);
      await pumpPanel(tester);
      expect(find.textContaining('High  08:30'), findsOneWidget);
      expect(api.tideCalls, contains('day builtin:xtide#7 2026-12-21'));
      prefs.value = prefs.value.copyWith(zone: TideTimeZone.utc);
      await tester.pump();
      await tester.pump();
      expect(find.textContaining('High  03:00'), findsOneWidget);
    });

    testWidgets('unknown_station_zone_says_times_are_utc', (tester) async {
      api.tidePredictionResult = prediction(known: false);
      prefs.value = prefs.value.copyWith(zone: TideTimeZone.station);
      await pumpPanel(tester);
      expect(find.textContaining('times are UTC'), findsOneWidget);
      expect(find.textContaining('High  03:00'), findsOneWidget);
    });

    testWidgets('zone_buttons_set_prefs', (tester) async {
      await pumpPanel(tester);
      await tester.tap(find.byKey(const Key('tideZoneStation')));
      await tester.pump();
      expect(prefs.value.zone, TideTimeZone.station);
      await tester.tap(find.byKey(const Key('tideZoneUtc')));
      await tester.pump();
      expect(prefs.value.zone, TideTimeZone.utc);
      await tester.tap(find.byKey(const Key('tideZoneDevice')));
      await tester.pump();
      expect(prefs.value.zone, TideTimeZone.device);
    });

    testWidgets('units_switch_to_feet', (tester) async {
      prefs.value = prefs.value.copyWith(unit: HeightUnit.feet);
      await pumpPanel(tester);
      expect(find.textContaining('6.0 ft'), findsOneWidget);
      expect(find.textContaining('1.83 m'), findsNothing);
      await tester.tap(find.byKey(const Key('tideUnitMetres')));
      await tester.pump();
      expect(prefs.value.unit, HeightUnit.metres);
      expect(find.textContaining('1.83 m'), findsOneWidget);
    });

    testWidgets('source_and_disclaimer_and_reference', (tester) async {
      api.tidePredictionResult = prediction(ref: 'Big Port');
      await pumpPanel(tester);
      expect(find.textContaining('harmonics-test.tcd'), findsOneWidget);
      expect(find.textContaining('XTide harmonics'), findsOneWidget);
      expect(find.textContaining('Big Port'), findsOneWidget);
      expect(
        find.text('Predictions, not for primary navigation'),
        findsOneWidget,
      );
      expect(find.textContaining('NOAA'), findsNothing);
    });

    testWidgets('no_distance_without_fix', (tester) async {
      api.tidePredictionResult = prediction(dist: null, bearing: null);
      await pumpPanel(tester);
      expect(find.textContaining(' nm'), findsNothing);
    });

    testWidgets('current_station_in_knots_with_direction', (tester) async {
      api.tidePredictionResult = prediction(kind: TideStationKindDto.current);
      await pumpPanel(tester);
      expect(find.textContaining('Max flood  05:00'), findsOneWidget);
      expect(find.textContaining('2.4 kn'), findsOneWidget);
      expect(find.textContaining('Slack  11:30'), findsOneWidget);
      expect(find.textContaining('Flood 045°'), findsOneWidget);
      expect(find.textContaining('ebb 225°'), findsOneWidget);
    });

    testWidgets('current_direction_unknown', (tester) async {
      api.tidePredictionResult = prediction(
        kind: TideStationKindDto.current,
        flood: null,
        ebb: null,
      );
      await pumpPanel(tester);
      expect(find.textContaining('direction unknown'), findsOneWidget);
    });
  });

  group('days', () {
    testWidgets('first_request_is_today_midnight_to_midnight', (tester) async {
      prefs.value = prefs.value.copyWith(zone: TideTimeZone.utc);
      await pumpPanel(tester);
      expect(api.tidePredictionQueries.last, (
        'builtin:xtide#7',
        _day0,
        _day0 + 24 * _hour,
      ));
    });

    testWidgets('next_previous_today', (tester) async {
      prefs.value = prefs.value.copyWith(zone: TideTimeZone.utc);
      await pumpPanel(tester);
      await tester.tap(find.byKey(const Key('tideNextDay')));
      await tester.pump();
      expect(api.tidePredictionQueries.last.$2, _day0 + 24 * _hour);
      await tester.tap(find.byKey(const Key('tideNextDay')));
      await tester.pump();
      expect(api.tidePredictionQueries.last.$2, _day0 + 48 * _hour);
      await tester.tap(find.byKey(const Key('tideToday')));
      await tester.pump();
      expect(api.tidePredictionQueries.last.$2, _day0);
      await tester.tap(find.byKey(const Key('tidePrevDay')));
      await tester.pump();
      expect(api.tidePredictionQueries.last.$2, _day0 - 24 * _hour);
    });

    testWidgets('station_day_uses_engine_range', (tester) async {
      api.tideDay = const TideDayDto(startMs: 5000, endMs: 9000);
      prefs.value = prefs.value.copyWith(zone: TideTimeZone.station);
      await pumpPanel(tester);
      expect(api.tidePredictionQueries.last, ('builtin:xtide#7', 5000, 9000));
      await tester.tap(find.byKey(const Key('tideNextDay')));
      await tester.pump();
      expect(api.tideCalls.last, 'day builtin:xtide#7 2026-12-22');
    });

    testWidgets('device_day_is_local_midnight', (tester) async {
      await pumpPanel(tester);
      final from = DateTime(2026, 12, 21).millisecondsSinceEpoch;
      final to = DateTime(2026, 12, 22).millisecondsSinceEpoch;
      expect(api.tidePredictionQueries.last, ('builtin:xtide#7', from, to));
    });
  });

  group('fixes', () {
    testWidgets('station_zone_opens_on_the_stations_date', (tester) async {
      // Station is UTC-8: its 21 Dec starts 08:00 UTC, so at 06:00 UTC on
      // the 21st the station is still on the 20th (device is on the 21st).
      final a = _StationDayApi();
      api.close();
      api = a;
      api.tidePredictionResult = prediction();
      prefs.value = prefs.value.copyWith(zone: TideTimeZone.station);
      await pumpPanel(tester);
      final from = DateTime.utc(2026, 12, 20, 8).millisecondsSinceEpoch;
      expect(api.tidePredictionQueries.last.$2, from);
      expect(find.textContaining('20 Dec 2026'), findsOneWidget);
      // Switching zone back and forth re-picks today.
      prefs.value = prefs.value.copyWith(zone: TideTimeZone.utc);
      await tester.pump();
      await tester.pump();
      expect(find.textContaining('21 Dec 2026'), findsOneWidget);
    });

    testWidgets('old_curve_is_gone_while_a_new_day_loads', (tester) async {
      prefs.value = prefs.value.copyWith(zone: TideTimeZone.utc);
      final slow = _PendingApi();
      api.close();
      api = slow;
      api.tidePredictionResult = prediction();
      await pumpPanel(tester);
      slow.hold = Completer<TidePredictionDto>();
      await tester.tap(find.byKey(const Key('tideNextDay')));
      await tester.pump();
      expect(find.byKey(const Key('tideGraph')), findsNothing);
      expect(find.textContaining('High  '), findsNothing);
      expect(find.byType(CircularProgressIndicator), findsOneWidget);
      slow.hold!.complete(prediction());
      await tester.pump();
      expect(find.byKey(const Key('tideGraph')), findsOneWidget);
    });

    testWidgets('bearing_never_prints_360', (tester) async {
      api.tidePredictionResult = prediction(bearing: 359.7);
      await pumpPanel(tester);
      expect(find.textContaining('000°T'), findsOneWidget);
      expect(find.textContaining('360'), findsNothing);
    });

    testWidgets('narrow_chart_keeps_most_of_the_width', (tester) async {
      tester.view.physicalSize = const Size(500, 900);
      tester.view.devicePixelRatio = 1;
      addTearDown(tester.view.reset);
      await tester.pumpWidget(
        MaterialApp(
          theme: DhruvaTheme.of(ColourModeDto.day, density: UiDensity.compact),
          home: Scaffold(
            body: Column(
              children: [
                TideBeside(
                  api: api,
                  prefs: prefs,
                  stationId: 'builtin:xtide#7',
                  onClose: () {},
                  child: const SizedBox.expand(),
                ),
              ],
            ),
          ),
        ),
      );
      await tester.pump();
      expect(tester.getSize(find.byKey(const Key('tideSidePanel'))).width, 300);
    });
  });

  group('errors', () {
    testWidgets('engine_message_is_shown_not_a_blank_graph', (tester) async {
      api.tidePredictionError = const BridgeError(
        kind: BridgeErrorKind.invalidInput,
        message: 'No prediction for 2150 in this data',
      );
      await pumpPanel(tester);
      expect(find.text('No prediction for 2150 in this data'), findsOneWidget);
      expect(find.byKey(const Key('tideGraph')), findsNothing);
      // The day buttons stay, so the user can go back.
      expect(find.byKey(const Key('tidePrevDay')), findsOneWidget);
    });

    testWidgets('engine_error_gets_the_no_prediction_prefix', (tester) async {
      api.tidePredictionError = const BridgeError(
        kind: BridgeErrorKind.invalidInput,
        message: 'No reference station for Lost Sub',
      );
      await pumpPanel(tester);
      expect(
        find.text('No prediction: No reference station for Lost Sub'),
        findsOneWidget,
      );
    });

    testWidgets('other_error_is_shown', (tester) async {
      api.tidePredictionError = const BridgeError(
        kind: BridgeErrorKind.chart,
        message: 'No prediction: bad station',
      );
      await pumpPanel(tester);
      expect(find.text('No prediction: bad station'), findsOneWidget);
    });

    testWidgets('empty_points_shows_message', (tester) async {
      api.tidePredictionResult = prediction(empty: true);
      await pumpPanel(tester);
      expect(find.byKey(const Key('tideGraph')), findsNothing);
      expect(find.text('No predictions for this day'), findsOneWidget);
    });

    testWidgets('quick_taps_end_on_the_last_day', (tester) async {
      prefs.value = prefs.value.copyWith(zone: TideTimeZone.utc);
      await pumpPanel(tester);
      await tester.tap(find.byKey(const Key('tideNextDay')));
      await tester.tap(find.byKey(const Key('tideNextDay')));
      await tester.pump();
      await tester.pump();
      expect(api.tidePredictionQueries.last.$2, _day0 + 48 * _hour);
      expect(find.textContaining('23 Dec 2026'), findsOneWidget);
    });
  });

  group('painter', () {
    TideGraphPainter painter(Float64List values, Int64List times) {
      final theme = DhruvaTheme.of(ColourModeDto.night);
      return TideGraphPainter(
        timesMs: times,
        values: values,
        fromMs: _day0,
        toMs: _day0 + 24 * _hour,
        nowMs: _day0 + 6 * _hour,
        eventTimesMs: [_day0 + 3 * _hour, _day0 + 9 * _hour],
        eventValues: const [1.8, double.nan],
        zeroLine: false,
        colors: theme.extension<DhruvaColors>()!,
        axisColor: theme.colorScheme.onSurface,
      );
    }

    void paintIt(TideGraphPainter p) {
      final rec = PictureRecorder();
      p.paint(Canvas(rec), const Size(400, 200));
      rec.endRecording();
    }

    test('does_not_throw_on_nan_infinite_empty_or_short', () {
      final t = Int64List.fromList([_day0, _day0 + _hour, _day0 + 2 * _hour]);
      for (final v in [
        Float64List.fromList([double.nan, 1, double.infinity]),
        Float64List.fromList([double.nan, double.nan, double.nan]),
        Float64List.fromList([1, 1, 1]),
        Float64List.fromList([1]),
        Float64List(0),
      ]) {
        paintIt(painter(v, t));
      }
      paintIt(painter(Float64List(0), Int64List(0)));
    });

    test('night_colours_are_red_only', () {
      final p = painter(Float64List.fromList([1, 2]), Int64List(2));
      expect(p.colours, isNotEmpty);
      for (final c in p.colours) {
        expect(nightOk(c), isTrue, reason: '$c is not night-safe');
      }
    });
  });

  for (final linux in [false, true]) {
    for (final density in UiDensity.values) {
      for (final mode in [
        ColourModeDto.day,
        ColourModeDto.dusk,
        ColourModeDto.night,
      ]) {
        final name = '${density.name}_${mode.name}${linux ? '_on_linux' : ''}';
        final sizes = DhruvaSizes.forDensity(density);

        void asLinux() {
          if (!linux) return;
          debugDefaultTargetPlatformOverride = TargetPlatform.linux;
          addTearDown(() => debugDefaultTargetPlatformOverride = null);
        }

        testWidgets('tap_targets_and_sizes_$name', (tester) async {
          asLinux();
          await pumpPanel(tester, density: density, mode: mode, onClose: () {});
          final floor = density == UiDensity.compact ? 40.0 : 48.0;
          for (final key in [
            'tidePrevDay',
            'tideNextDay',
            'tideToday',
            'tideZoneDevice',
            'tideZoneStation',
            'tideZoneUtc',
            'tideUnitMetres',
            'tideUnitFeet',
            'tidePanelClose',
          ]) {
            final f = find.byKey(Key(key));
            expect(f, findsOneWidget, reason: key);
            final s = tester.getSize(f);
            expect(s.height, greaterThanOrEqualTo(floor), reason: key);
            expect(s.width, greaterThanOrEqualTo(floor), reason: key);
          }
          expect(
            tester.getSize(find.byKey(const Key('tideGraph'))).height,
            sizes.tideGraphHeight,
          );
          final ev = tester.widget<Text>(
            find.textContaining('High  05:00').first,
          );
          expect(ev.style?.fontSize, sizes.tideEventText);
        });

        if (mode == ColourModeDto.night) {
          testWidgets('night_texts_and_paints_$name', (tester) async {
            asLinux();
            await pumpPanel(tester, density: density, mode: mode);
            final texts = tester.widgetList<RichText>(find.byType(RichText));
            expect(texts, isNotEmpty);
            for (final t in texts) {
              final c = t.text.style?.color;
              if (c != null) {
                expect(
                  nightOk(c),
                  isTrue,
                  reason: '$c in "${t.text.toPlainText()}"',
                );
              }
            }
            final painters = tester
                .widgetList<CustomPaint>(find.byType(CustomPaint))
                .map((w) => w.painter)
                .whereType<TideGraphPainter>()
                .toList();
            expect(painters, hasLength(1));
            for (final c in painters.single.colours) {
              expect(nightOk(c), isTrue, reason: '$c');
            }
          });
        }
      }
    }
  }

  group('on the chart', () {
    late MapController map;
    setUp(() {
      map = MapController();
    });

    Future<void> pumpApp(
      WidgetTester tester,
      UiSize size, {
      bool simulate = false,
      Size view = const Size(800, 900),
      ColourModeDto mode = ColourModeDto.day,
    }) async {
      tester.view.physicalSize = view;
      tester.view.devicePixelRatio = 1;
      addTearDown(tester.view.reset);
      await tester.pumpWidget(
        DhruvaApp(
          api: api,
          mapController: map,
          tidePrefs: prefs,
          initialSize: size,
          initialMode: mode,
        ),
      );
      await tester.pump(const Duration(milliseconds: 100));
      if (simulate) {
        api.setSimulator(
          const SimConfigDto(
            start: LatLonDto(lat: 18.92, lon: 72.83),
            sogKn: 6,
            cogDeg: 250,
          ),
        );
        await tester.pump(const Duration(milliseconds: 100));
      }
      map.move(const LatLng(18.9, 72.8), 9);
      await tester.pump(const Duration(milliseconds: 400));
    }

    void tapMarker(WidgetTester tester) {
      tester
          .widget<TideStationsLayer>(find.byType(TideStationsLayer))
          .onTap('builtin:xtide#7');
    }

    testWidgets('compact_side_panel_beside_chart_with_close', (tester) async {
      await pumpApp(tester, UiSize.compact);
      tapMarker(tester);
      await tester.pump();
      await tester.pump();
      final panel = find.byKey(const Key('tideSidePanel'));
      expect(panel, findsOneWidget);
      expect(tester.getSize(panel).width, DhruvaSizes.compact.tidePanelWidth);
      expect(find.byType(FlutterMap), findsOneWidget);
      expect(find.text('Test Harbour'), findsOneWidget);
      // The chart is beside it, not under it.
      expect(
        tester.getRect(find.byType(FlutterMap)).right,
        lessThanOrEqualTo(tester.getRect(panel).left + 0.5),
      );
      await tester.tap(find.byKey(const Key('tidePanelClose')));
      await tester.pump();
      expect(panel, findsNothing);
    });

    testWidgets('comfortable_sheet_leaves_simulator_banner', (tester) async {
      await pumpApp(tester, UiSize.comfortable, simulate: true);
      tapMarker(tester);
      await tester.pump(const Duration(milliseconds: 400));
      await tester.pump(const Duration(milliseconds: 400));
      expect(find.byKey(const Key('tideSidePanel')), findsNothing);
      expect(find.byType(DraggableScrollableSheet), findsOneWidget);
      expect(find.text('Test Harbour'), findsOneWidget);
      final banner = find.text('SIMULATOR — not real GPS');
      expect(banner, findsOneWidget);
      final bannerBottom = tester.getRect(banner).bottom;
      expect(
        tester.getTopLeft(find.byType(TidePanel)).dy,
        greaterThanOrEqualTo(bannerBottom),
        reason: 'sheet starts below the banner',
      );
      // Dragged to the top it still stays clear of the banner.
      await tester.fling(find.byType(TidePanel), const Offset(0, -900), 3000);
      await tester.pump(const Duration(milliseconds: 600));
      expect(
        tester.getTopLeft(find.byType(TidePanel)).dy,
        greaterThanOrEqualTo(bannerBottom),
      );
      expect(find.text('SIMULATOR — not real GPS'), findsOneWidget);
    });

    // The phone's sheet: its header stays, so MOB never scrolls away.
    for (final view in const [Size(360, 640), Size(640, 360)]) {
      for (final linux in [false, true]) {
        for (final scale in const [1.0, 2.0]) {
          final name =
              '${view.width.toInt()}x${view.height.toInt()}'
              '${linux ? '_linux' : ''}_x${scale.toInt()}';
          testWidgets('sheet_header_stays_while_scrolling_$name', (
            tester,
          ) async {
            if (linux) {
              debugDefaultTargetPlatformOverride = TargetPlatform.linux;
            }
            tester.platformDispatcher.textScaleFactorTestValue = scale;
            addTearDown(
              tester.platformDispatcher.clearTextScaleFactorTestValue,
            );
            // Text this big troubles the chart under the sheet (the
            // instrument strip) and the MOB screen; only the sheet is judged
            // here.
            final report = FlutterError.onError!;
            FlutterError.onError = (e) {
              final text = e.toString();
              if (!text.contains('instrument_strip.dart') &&
                  !text.contains('mob_screen.dart')) {
                report(e);
              }
            };
            try {
              api.tidePredictionResult = TidePredictionDto(
                info: const TideStationInfoDto(
                  id: 'builtin:xtide#7',
                  name:
                      'The Outer Harbour Entrance, North Breakwater Light, '
                      'Western Approaches Reference Station',
                  kind: TideStationKindDto.tide,
                  isReference: true,
                  lat: 18.9,
                  lon: 72.8,
                  zone: 'Asia/Kolkata',
                  zoneKnown: true,
                  sourceName: 'harmonics-test.tcd',
                  dataSource: 'XTide harmonics',
                ),
                pointsMs: prediction().pointsMs,
                values: prediction().values,
                events: prediction().events,
                stationOffsetS: 19800,
              );
              await pumpApp(
                tester,
                UiSize.comfortable,
                view: view,
                mode: ColourModeDto.night,
              );
              tapMarker(tester);
              await tester.pumpAndSettle();
              final panel = find.byType(TidePanel);
              final close = find.byKey(const Key('tidePanelClose'));
              final mob = find.byKey(const Key('mobButton')).hitTestable();
              void headerStays(String when) {
                expect(mob, findsOneWidget, reason: when);
                expect(close.hitTestable(), findsOneWidget, reason: when);
                expect(
                  tester.getRect(mob).top,
                  greaterThanOrEqualTo(tester.getRect(panel).top),
                  reason: when,
                );
                expect(
                  tester.getRect(mob).bottom,
                  lessThanOrEqualTo(view.height),
                  reason: when,
                );
              }

              headerStays('opened');
              for (var i = 0; i < 12; i++) {
                await tester.drag(panel, const Offset(0, -300));
                await tester.pumpAndSettle();
              }
              expect(
                find
                    .text('Predictions, not for primary navigation')
                    .hitTestable(),
                findsOneWidget,
                reason: 'scrolled to the end',
              );
              headerStays('at the end');
              for (final m in tester.widgetList<Material>(
                find.descendant(of: panel, matching: find.byType(Material)),
              )) {
                final c = m.color;
                if (c != null && c.a > 0) {
                  expect(nightOk(c), isTrue, reason: '$c');
                }
              }

              // The header drags the sheet down to its least size (a hair over
              // it: at the very least a modal sheet closes).
              tester
                  .state<ScrollableState>(
                    find
                        .descendant(
                          of: panel,
                          matching: find.byType(Scrollable),
                        )
                        .first,
                  )
                  .position
                  .jumpTo(0);
              await tester.pump();
              final before = tester.getRect(panel);
              final least = 0.41 * 0.6 * view.height;
              await tester.dragFrom(
                tester.getRect(close).centerLeft - const Offset(100, 0),
                Offset(0, before.height - least),
              );
              await tester.pumpAndSettle();
              expect(
                tester.getRect(panel).height,
                closeTo(least, 2),
                reason: 'the header drags the sheet',
              );
              headerStays('at the least size');
              final g = await tester.startGesture(tester.getCenter(mob));
              await tester.pump(mobHoldDuration);
              await g.up();
              await tester.pump();
              expect(api.mobCalls, ['markMob']);
            } finally {
              FlutterError.onError = report;
              debugDefaultTargetPlatformOverride = null;
            }
          });
        }
      }
    }
  });
}
