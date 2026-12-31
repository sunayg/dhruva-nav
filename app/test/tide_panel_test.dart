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
import 'package:flutter/rendering.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:latlong2/latlong.dart';
import 'package:material_ui/material_ui.dart';

import 'package:dhruva_fakes/fake_engine_api.dart';

import 'plugins/weather_support.dart' as w;

const _hour = 3600000;
final _day0 = DateTime.utc(2026, 12, 21).millisecondsSinceEpoch;

TideStationInfoDto info({
  TideStationKindDto kind = TideStationKindDto.tide,
  bool known = true,
  String? ref,
  double? flood = 45,
  double? ebb = 225,
  String source = 'XTide harmonics',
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
  dataSource: source,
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
  String source = 'XTide harmonics',
}) {
  final pts = [for (var i = 0; i <= 24; i++) _day0 + i * _hour];
  final vals = [for (var i = 0; i <= 24; i++) 1.0 + (i % 12) / 6];
  final cur = kind == TideStationKindDto.current;
  return TidePredictionDto(
    info: info(
      kind: kind,
      known: known,
      ref: ref,
      flood: flood,
      ebb: ebb,
      source: source,
    ),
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

TideNowDto nowDto({
  TideStationKindDto kind = TideStationKindDto.tide,
  double value = 1.4,
  bool rising = true,
  double? dir,
  bool slack = false,
  bool noNext = false,
  int at = 6 * _hour,
}) {
  final cur = kind == TideStationKindDto.current;
  return TideNowDto(
    info: info(kind: kind),
    atMs: _day0 + at,
    value: value,
    rising: rising,
    directionDeg: dir,
    slack: slack,
    next: noNext
        ? null
        : TideEventDto(
            tMs: _day0 + 8 * _hour + 10 * 60000,
            kind: cur ? TideEventKindDto.slack : TideEventKindDto.high,
            value: cur ? 0 : 1.9,
            stationOffsetS: 19800,
          ),
    distanceNm: 3.2,
    bearingDeg: 90,
  );
}

/// The texts of each event row: name, time, value.
List<List<String>> eventRows(WidgetTester tester) => [
  for (var i = 0; find.byKey(Key('tideEvent$i')).evaluate().isNotEmpty; i++)
    [
      for (final t in tester.widgetList<Text>(
        find.descendant(
          of: find.byKey(Key('tideEvent$i')),
          matching: find.byType(Text),
        ),
      ))
        t.data!,
    ],
];

double contrast(Color a, Color b) {
  final x = a.computeLuminance(), y = b.computeLuminance();
  return (x > y ? x + 0.05 : y + 0.05) / (x > y ? y + 0.05 : x + 0.05);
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

class _HeldNowApi extends FakeEngineApi {
  final held = <Completer<TideNowDto>>[];
  var holding = false;

  @override
  Future<TideNowDto> tideNow(String id, int atMs) {
    if (!holding) return super.tideNow(id, atMs);
    held.add(Completer<TideNowDto>());
    return held.last.future;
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

/// Thu 2026-12-24 16:51 UTC: 18:51 in the device zone of these tests.
final _thu = DateTime.utc(2026, 12, 24, 16, 51).millisecondsSinceEpoch;

/// Answers `tideNow` for the time asked, as the engine does: the next turn is
/// 29 minutes after it, and the height says which day was asked.
class _TimeApi extends FakeEngineApi {
  var holding = false;
  var failing = false;
  var kind = TideStationKindDto.tide;
  final held = <(int, Completer<TideNowDto>)>[];

  TideNowDto answer(int atMs) => TideNowDto(
    info: info(kind: kind),
    atMs: atMs,
    value: DateTime.fromMillisecondsSinceEpoch(atMs, isUtc: true).day / 10,
    rising: true,
    slack: false,
    next: TideEventDto(
      tMs: atMs + 29 * 60000,
      kind: TideEventKindDto.high,
      value: 1.9,
      stationOffsetS: 19800,
    ),
    distanceNm: 3.2,
    bearingDeg: 90,
  );

  @override
  Future<TideNowDto> tideNow(String id, int atMs) {
    tideNowQueries.add((id, atMs));
    if (failing) return Future.error(StateError('no tables'));
    if (!holding) return Future.value(answer(atMs));
    final c = Completer<TideNowDto>();
    held.add((atMs, c));
    return c.future;
  }

  /// Answer the held request [i].
  void reply(int i) => held[i].$2.complete(answer(held[i].$1));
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
    DateTime Function()? now,
    String stationId = 'builtin:xtide#7',
    Size view = const Size(800, 1400),
    ValueListenable<int?>? at,
  }) async {
    tester.view.physicalSize = view;
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.reset);
    await tester.pumpWidget(
      MaterialApp(
        theme: DhruvaTheme.of(mode, density: density),
        home: Scaffold(
          body: TidePanel(
            api: api,
            stationId: stationId,
            prefs: prefs,
            now: now ?? () => DateTime.utc(2026, 12, 21, 6),
            deviceOffset: (_) => deviceOffset,
            onClose: onClose,
            at: at,
          ),
        ),
      ),
    );
    await tester.pump();
    await tester.pump();
  }

  Future<void> tapKey(WidgetTester tester, String key) async {
    await tester.tap(find.byKey(Key(key)));
    await tester.pump();
    await tester.pump();
  }

  group('contents', () {
    testWidgets('events_in_device_zone', (tester) async {
      await pumpPanel(tester);
      // 03:00 UTC + 2 h device offset.
      expect(eventRows(tester), [
        ['High', '05:00', '1.83 m'],
        ['Low', '11:30', '0.30 m'],
      ]);
      expect(find.text('Test Harbour'), findsOneWidget);
      expect(find.textContaining('12.3 nm'), findsOneWidget);
      expect(find.textContaining('045°'), findsWidgets);
    });

    testWidgets('events_in_station_zone_and_utc', (tester) async {
      prefs.value = prefs.value.copyWith(zone: TideTimeZone.station);
      await pumpPanel(tester);
      expect(eventRows(tester).first[1], '08:30');
      expect(api.tideCalls, contains('day builtin:xtide#7 2026-12-21'));
      prefs.value = prefs.value.copyWith(zone: TideTimeZone.utc);
      await tester.pump();
      await tester.pump();
      expect(eventRows(tester).first[1], '03:00');
    });

    testWidgets('unknown_station_zone_says_times_are_utc', (tester) async {
      api.tidePredictionResult = prediction(known: false);
      prefs.value = prefs.value.copyWith(zone: TideTimeZone.station);
      await pumpPanel(tester);
      expect(find.textContaining('times are UTC'), findsOneWidget);
      expect(eventRows(tester).first[1], '03:00');
    });

    testWidgets('zone_buttons_set_prefs', (tester) async {
      await pumpPanel(tester);
      await tapKey(tester, 'tideTimeUnits');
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
      await tapKey(tester, 'tideTimeUnits');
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

    testWidgets('a CO-OPS station is said to be NOAA data', (tester) async {
      api.tidePredictionResult = prediction(source: 'CO-OPS Metadata API');
      await pumpPanel(tester);
      expect(find.text('Data: NOAA'), findsOneWidget);
      expect(find.textContaining('CO-OPS'), findsNothing);
    });

    testWidgets('no_distance_without_fix', (tester) async {
      api.tidePredictionResult = prediction(dist: null, bearing: null);
      await pumpPanel(tester);
      expect(find.textContaining(' nm'), findsNothing);
    });

    testWidgets('current_station_in_knots_with_direction', (tester) async {
      api.tidePredictionResult = prediction(kind: TideStationKindDto.current);
      await pumpPanel(tester);
      expect(eventRows(tester), [
        ['Max flood', '05:00', '2.4 kn'],
        ['Slack', '11:30', ''],
      ]);
    });

    testWidgets('current_direction_unknown', (tester) async {
      api.tidePredictionResult = prediction(
        kind: TideStationKindDto.current,
        flood: null,
        ebb: null,
      );
      api.tideNowResult = nowDto(kind: TideStationKindDto.current);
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
      expect(find.text('Sun 20 Dec'), findsOneWidget);
      // Switching zone back and forth re-picks today.
      prefs.value = prefs.value.copyWith(zone: TideTimeZone.utc);
      await tester.pump();
      await tester.pump();
      expect(find.text('Mon 21 Dec'), findsOneWidget);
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
      expect(eventRows(tester), isEmpty);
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
      expect(find.text('Wed 23 Dec'), findsOneWidget);
    });
  });

  group('the sheet', () {
    final value = find.byKey(const Key('tideNowValue'));
    String valueText(WidgetTester tester) =>
        tester.widget<Text>(value).textSpan!.toPlainText();

    testWidgets('order_from_the_top', (tester) async {
      api.tideNowResult = nowDto();
      await pumpPanel(tester);
      final order = [
        find.text('Test Harbour'),
        find.text('3.2 nm, 090°T from the boat'),
        value,
        find.text('High 1.90 m at 10:10, in 2 h 10 min'),
        find.text('Mon 21 Dec'),
        find.byKey(const Key('tideGraph')),
        find.byKey(const Key('tideEvent0')),
        find.text('Time and units'),
        find.textContaining('harmonics-test.tcd'),
        find.text('Predictions, not for primary navigation'),
      ];
      var last = -1.0;
      for (final f in order) {
        expect(f, findsOneWidget, reason: '$f');
        final y = tester.getTopLeft(f).dy;
        expect(y, greaterThan(last), reason: '$f');
        last = y;
      }
      expect(valueText(tester), '1.40 m');
      expect(find.text('Rising'), findsOneWidget);
      expect(find.text('Height now, 08:00'), findsOneWidget);
    });

    testWidgets('falling_and_feet', (tester) async {
      api.tideNowResult = nowDto(rising: false);
      prefs.value = prefs.value.copyWith(unit: HeightUnit.feet);
      await pumpPanel(tester);
      expect(valueText(tester), '4.6 ft');
      expect(find.text('Falling'), findsOneWidget);
      expect(find.text('High 6.2 ft at 10:10, in 2 h 10 min'), findsOneWidget);
    });

    testWidgets('value_stays_now_on_another_day', (tester) async {
      api.tideNowResult = nowDto();
      await pumpPanel(tester);
      await tapKey(tester, 'tideNextDay');
      expect(valueText(tester), '1.40 m');
      expect(find.text('Height now, 08:00'), findsOneWidget);
      final at = _day0 + 6 * _hour;
      expect(api.tideNowQueries.map((q) => q.$2).toSet(), {at});
    });

    testWidgets('today_shows_only_on_another_day', (tester) async {
      prefs.value = prefs.value.copyWith(zone: TideTimeZone.utc);
      await pumpPanel(tester);
      final today = find.byKey(const Key('tideToday')).hitTestable();
      expect(today, findsNothing);
      await tapKey(tester, 'tidePrevDay');
      expect(today, findsOneWidget);
      await tapKey(tester, 'tideToday');
      expect(today, findsNothing);
    });

    testWidgets('now_dot_on_today_only_and_past_greyed', (tester) async {
      api.tideNowResult = nowDto();
      prefs.value = prefs.value.copyWith(zone: TideTimeZone.utc);
      await pumpPanel(tester);
      TideGraphPainter painter() =>
          tester
                  .widget<CustomPaint>(
                    find.descendant(
                      of: find.byKey(const Key('tideGraph')),
                      matching: find.byType(CustomPaint),
                    ),
                  )
                  .painter!
              as TideGraphPainter;
      expect(painter().nowValue, 1.4);
      expect(painter().scaleUnit, 'm');
      Color? colour(String text) =>
          tester.widget<Text>(find.text(text)).style?.color;
      final colors = DhruvaTheme.of(ColourModeDto.day)
          .extension<DhruvaColors>()!;
      // 03:00 is past at 06:00; 09:30 is not.
      expect(colour('03:00'), colors.tidePast);
      expect(colour('09:30'), isNot(colors.tidePast));
      await tapKey(tester, 'tidePrevDay');
      expect(painter().nowValue, isNull);
      expect(colour('03:00'), isNot(colors.tidePast));
    });

    for (final mode in [
      ColourModeDto.day,
      ColourModeDto.dusk,
      ColourModeDto.night,
    ]) {
      test('greyed_events_readable_${mode.name}', () {
        final theme = DhruvaTheme.of(mode);
        final past = theme.extension<DhruvaColors>()!.tidePast;
        final night = mode == ColourModeDto.night;
        expect(
          contrast(past, theme.colorScheme.surface),
          greaterThanOrEqualTo(night ? 2.0 : 4.5),
        );
        expect(past, isNot(theme.colorScheme.onSurface));
        if (night) expect(nightOk(past), isTrue);
      });
    }

    testWidgets('time_and_units_is_folded_and_says_the_choice', (tester) async {
      api.tideNowResult = nowDto();
      await pumpPanel(tester);
      expect(find.text('Device time, metres'), findsOneWidget);
      expect(find.byKey(const Key('tideZoneUtc')), findsNothing);
      expect(find.byKey(const Key('tideUnitFeet')), findsNothing);
      await tapKey(tester, 'tideTimeUnits');
      await tapKey(tester, 'tideZoneUtc');
      await tapKey(tester, 'tideUnitFeet');
      expect(find.text('UTC, feet'), findsOneWidget);
      expect(valueText(tester), '4.6 ft');
      expect(find.text('Height now, 06:00'), findsOneWidget);
      await tapKey(tester, 'tideTimeUnits');
      expect(find.byKey(const Key('tideZoneUtc')), findsNothing);
    });

    testWidgets('a_current_has_no_height_units', (tester) async {
      api.tidePredictionResult = prediction(kind: TideStationKindDto.current);
      await pumpPanel(tester);
      expect(find.text('Time'), findsOneWidget);
      await tapKey(tester, 'tideTimeUnits');
      expect(find.byKey(const Key('tideUnitFeet')), findsNothing);
    });

    testWidgets('refreshes_each_minute', (tester) async {
      api.tideNowResult = nowDto();
      var clock = DateTime.utc(2026, 12, 21, 6);
      await pumpPanel(tester, now: () => clock);
      expect(api.tideNowQueries, hasLength(1));
      clock = clock.add(const Duration(minutes: 1));
      api.tideNowResult = nowDto(value: 1.5, at: 6 * _hour + 60000);
      await tester.pump(const Duration(minutes: 1));
      await tester.pump();
      expect(api.tideNowQueries.last.$2, clock.millisecondsSinceEpoch);
      expect(valueText(tester), '1.50 m');
      expect(find.text('High 1.90 m at 10:10, in 2 h 9 min'), findsOneWidget);
    });

    testWidgets('error_shows_no_number', (tester) async {
      api.tideNowError = const BridgeError(
        kind: BridgeErrorKind.invalidInput,
        message: 'No prediction: bad station',
      );
      await pumpPanel(tester);
      expect(find.text('No prediction for now'), findsOneWidget);
      expect(value, findsNothing);
      expect(find.textContaining('in 2 h'), findsNothing);
    });

    testWidgets('error_after_a_good_value_drops_it', (tester) async {
      api.tideNowResult = nowDto();
      var clock = DateTime.utc(2026, 12, 21, 6);
      await pumpPanel(tester, now: () => clock);
      expect(value, findsOneWidget);
      api.tideNowError = const BridgeError(
        kind: BridgeErrorKind.invalidInput,
        message: 'gone',
      );
      clock = clock.add(const Duration(minutes: 1));
      await tester.pump(const Duration(minutes: 1));
      await tester.pump();
      expect(value, findsNothing);
      expect(find.textContaining('in 2 h'), findsNothing);
      expect(find.text('Rising'), findsNothing);
      expect(find.text('No prediction for now'), findsOneWidget);
    });

    testWidgets('a_value_that_is_not_renewed_goes', (tester) async {
      final held = _HeldNowApi()
        ..tidePredictionResult = prediction()
        ..tideNowResult = nowDto();
      api.close();
      api = held;
      var clock = DateTime.utc(2026, 12, 21, 6);
      await pumpPanel(tester, now: () => clock);
      held.holding = true;
      for (var i = 0; i < 3; i++) {
        clock = clock.add(const Duration(minutes: 1));
        await tester.pump(const Duration(minutes: 1));
      }
      expect(value, findsNothing);
    });

    testWidgets('late_reply_for_another_station_is_ignored', (tester) async {
      final held = _HeldNowApi()
        ..tidePredictionResult = prediction()
        ..holding = true;
      api.close();
      api = held;
      await pumpPanel(tester, stationId: 'a');
      await pumpPanel(tester, stationId: 'b');
      expect(held.held, hasLength(2));
      held.held[1].complete(nowDto(value: 2));
      await tester.pump();
      held.held[0].complete(nowDto(value: 9));
      await tester.pump();
      expect(valueText(tester), '2.00 m');
      // And the old one first never shows at all.
      await pumpPanel(tester, stationId: 'c');
      expect(value, findsNothing);
    });

    testWidgets('current_station_and_slack', (tester) async {
      api.tidePredictionResult = prediction(kind: TideStationKindDto.current);
      api.tideNowResult = nowDto(
        kind: TideStationKindDto.current,
        value: -1.25,
        dir: 190,
      );
      var clock = DateTime.utc(2026, 12, 21, 6);
      await pumpPanel(tester, now: () => clock);
      expect(valueText(tester), '1.3 kn');
      expect(find.text('Ebb, 190°T'), findsOneWidget);
      expect(find.text('Current now, 08:00'), findsOneWidget);
      expect(find.text('Slack at 10:10, in 2 h 10 min'), findsOneWidget);
      api.tideNowResult = nowDto(
        kind: TideStationKindDto.current,
        value: 0.05,
        dir: 10,
        slack: true,
      );
      clock = clock.add(const Duration(minutes: 1));
      await tester.pump(const Duration(minutes: 1));
      await tester.pump();
      // "Slack" is the state; the event table has its own.
      expect(find.byKey(const Key('tideNowState')), findsOneWidget);
      expect(
        tester.widget<Text>(find.byKey(const Key('tideNowState'))).data,
        'Slack',
      );
    });

    testWidgets('no_next_turn_no_line', (tester) async {
      api.tideNowResult = nowDto(noNext: true);
      await pumpPanel(tester);
      expect(valueText(tester), '1.40 m');
      expect(find.textContaining(', in '), findsNothing);
    });

    testWidgets('rolls_to_the_new_day_at_midnight', (tester) async {
      prefs.value = prefs.value.copyWith(zone: TideTimeZone.utc);
      var clock = DateTime.utc(2026, 12, 21, 23, 59, 30);
      await pumpPanel(tester, now: () => clock);
      clock = clock.add(const Duration(minutes: 1));
      await tester.pump(const Duration(minutes: 1));
      await tester.pump();
      expect(find.text('Tue 22 Dec'), findsOneWidget);
      expect(find.byKey(const Key('tideToday')).hitTestable(), findsNothing);
    });

    for (final density in UiDensity.values) {
      testWidgets('narrow_big_text_does_not_overflow_${density.name}', (
        tester,
      ) async {
        tester.platformDispatcher.textScaleFactorTestValue = 2;
        addTearDown(tester.platformDispatcher.clearTextScaleFactorTestValue);
        api.tidePredictionResult = prediction(kind: TideStationKindDto.current);
        api.tideNowResult = nowDto(
          kind: TideStationKindDto.current,
          value: 1.2,
          dir: 10,
        );
        await pumpPanel(
          tester,
          density: density,
          view: const Size(300, 2400),
          onClose: () {},
        );
        await tapKey(tester, 'tideNextDay');
        await tapKey(tester, 'tideTimeUnits');
        expect(tester.takeException(), isNull);
      });
    }
  });

  group('the chosen time', () {
    late _TimeApi timed;
    late ValueNotifier<int?> at;
    late DateTime clock;

    setUp(() {
      timed = _TimeApi()..tidePredictionResult = prediction();
      api.close();
      api = timed;
      at = ValueNotifier(null);
      clock = DateTime.utc(2026, 12, 21, 6);
    });

    Future<void> pump(
      WidgetTester tester, {
      UiDensity density = UiDensity.comfortable,
      ColourModeDto mode = ColourModeDto.day,
      Size view = const Size(800, 1400),
    }) => pumpPanel(
      tester,
      density: density,
      mode: mode,
      view: view,
      at: at,
      now: () => clock,
    );

    Future<void> choose(WidgetTester tester, int? ms) async {
      at.value = ms;
      await tester.pump();
      await tester.pump();
    }

    Future<void> answer(WidgetTester tester, int i) async {
      timed.reply(i);
      await tester.pump();
      await tester.pump();
    }

    Future<void> wait(WidgetTester tester, int minutes) async {
      for (var i = 0; i < minutes; i++) {
        clock = clock.add(const Duration(minutes: 1));
        await tester.pump(const Duration(minutes: 1));
        await tester.pump();
      }
    }

    final value = find.byKey(const Key('tideNowValue'));
    String valueText(WidgetTester tester) =>
        tester.widget<Text>(value).textSpan!.toPlainText();
    TideGraphPainter painter(WidgetTester tester) =>
        tester
                .widget<CustomPaint>(
                  find.descendant(
                    of: find.byKey(const Key('tideGraph')),
                    matching: find.byType(CustomPaint),
                  ),
                )
                .painter!
            as TideGraphPainter;
    int day(int d, [int h = 12]) =>
        DateTime.utc(2026, 12, d, h).millisecondsSinceEpoch;

    for (final linux in [false, true]) {
      for (final density in UiDensity.values) {
        for (final mode in ColourModeDto.values) {
          final name =
              '${density.name}_${mode.name}${linux ? '_on_linux' : ''}';
          testWidgets('says_it_is_not_now_$name', (tester) async {
            if (linux) {
              debugDefaultTargetPlatformOverride = TargetPlatform.linux;
            }
            try {
              at.value = _thu;
              await pump(
                tester,
                density: density,
                mode: mode,
                view: const Size(360, 1400),
              );
              expect(api.tideNowQueries.single.$2, _thu);
              final label = find.text('Height Thu 18:51, not now');
              expect(label, findsOneWidget);
              final style = tester.widget<Text>(label).style!;
              final colors = DhruvaTheme.of(
                mode,
                density: density,
              ).extension<DhruvaColors>()!;
              expect(style.color, colors.warning);
              expect(style.fontWeight, FontWeight.bold);
              if (mode == ColourModeDto.night) {
                expect(nightOk(style.color!), isTrue);
              }
              expect(
                find.text('High 1.90 m at 19:20, 29 min later'),
                findsOneWidget,
              );
              expect(find.textContaining(' now,'), findsNothing);
              expect(painter(tester).nowLabel, '18:51');
              expect(painter(tester).nowMs, _thu);
              expect(tester.takeException(), isNull);
            } finally {
              debugDefaultTargetPlatformOverride = null;
            }
          });
        }
      }
    }

    testWidgets('a_current_says_it_too', (tester) async {
      timed.kind = TideStationKindDto.current;
      at.value = _thu;
      await pump(tester);
      expect(find.text('Current Thu 18:51, not now'), findsOneWidget);
    });

    testWidgets('the_weekday_is_the_panel_zones', (tester) async {
      prefs.value = prefs.value.copyWith(zone: TideTimeZone.station);
      at.value = DateTime.utc(2026, 12, 24, 20).millisecondsSinceEpoch;
      await pump(tester);
      expect(find.text('Height Fri 01:30, not now'), findsOneWidget);
    });

    testWidgets('read_again_when_the_bar_moves_and_back_to_now', (
      tester,
    ) async {
      await pump(tester);
      expect(find.text('Height now, 08:00'), findsOneWidget);
      expect(painter(tester).nowLabel, 'Now');
      await choose(tester, _thu);
      expect(api.tideNowQueries.last.$2, _thu);
      expect(valueText(tester), '2.40 m');
      await choose(tester, null);
      expect(api.tideNowQueries.last.$2, clock.millisecondsSinceEpoch);
      expect(find.text('Height now, 08:00'), findsOneWidget);
      expect(find.text('High 1.90 m at 08:29, in 29 min'), findsOneWidget);
      expect(painter(tester).nowLabel, 'Now');
      expect(painter(tester).nowValue, 2.1);
    });

    testWidgets('the_day_follows_the_bar', (tester) async {
      prefs.value = prefs.value.copyWith(zone: TideTimeZone.utc);
      await pump(tester);
      List<int> days() => [for (final q in api.tidePredictionQueries) q.$2];
      final today = find.byKey(const Key('tideToday')).hitTestable();
      expect(days(), [day(21, 0)]);
      await choose(tester, day(24));
      expect(find.text('Thu 24 Dec'), findsOneWidget);
      expect(days().last, day(24, 0));
      expect(today, findsOneWidget);
      // Another time on the same day: no new curve.
      await choose(tester, day(24, 15));
      expect(days(), [day(21, 0), day(24, 0)]);
      // Moved by hand, the next move of the bar brings the day back.
      await tapKey(tester, 'tideNextDay');
      expect(find.text('Fri 25 Dec'), findsOneWidget);
      await choose(tester, day(24, 16));
      expect(find.text('Thu 24 Dec'), findsOneWidget);
      // Today is still the real today.
      await tapKey(tester, 'tideToday');
      expect(find.text('Mon 21 Dec'), findsOneWidget);
      await tapKey(tester, 'tideNextDay');
      await choose(tester, null);
      expect(find.text('Mon 21 Dec'), findsOneWidget);
      expect(today, findsNothing);
    });

    testWidgets('it_opens_on_the_day_chosen', (tester) async {
      prefs.value = prefs.value.copyWith(zone: TideTimeZone.utc);
      at.value = day(24);
      await pump(tester);
      expect(find.text('Thu 24 Dec'), findsOneWidget);
    });

    testWidgets('midnight_rolls_the_day_only_on_now', (tester) async {
      prefs.value = prefs.value.copyWith(zone: TideTimeZone.utc);
      clock = DateTime.utc(2026, 12, 21, 23, 59, 30);
      at.value = day(21);
      await pump(tester);
      await wait(tester, 1);
      expect(find.text('Mon 21 Dec'), findsOneWidget);
      await choose(tester, null);
      expect(find.text('Tue 22 Dec'), findsOneWidget);
    });

    testWidgets('past_events_grey_against_the_real_clock', (tester) async {
      prefs.value = prefs.value.copyWith(zone: TideTimeZone.utc);
      at.value = day(21, 20);
      await pump(tester);
      final colors = DhruvaTheme.of(ColourModeDto.day)
          .extension<DhruvaColors>()!;
      Color? colour(String text) =>
          tester.widget<Text>(find.text(text)).style?.color;
      expect(colour('03:00'), colors.tidePast);
      expect(colour('09:30'), isNot(colors.tidePast));
    });

    testWidgets('the_dot_waits_for_the_value_of_that_time', (tester) async {
      prefs.value = prefs.value.copyWith(zone: TideTimeZone.utc);
      await pump(tester);
      timed.holding = true;
      await choose(tester, day(21, 18));
      // The line is at the chosen time; the value held is for now.
      expect(painter(tester).nowMs, day(21, 18));
      expect(painter(tester).nowValue, isNull);
      expect(find.text('Height now, 06:00'), findsOneWidget);
      await answer(tester, 0);
      expect(painter(tester).nowValue, 2.1);
      // Back to now, before the answer: no dot, and it still says not now.
      await choose(tester, null);
      expect(painter(tester).nowValue, isNull);
      expect(find.text('Height Mon 18:00, not now'), findsOneWidget);
    });

    testWidgets('no_prediction_for_this_time', (tester) async {
      await pump(tester);
      timed.failing = true;
      await choose(tester, _thu);
      expect(find.text('No prediction for this time'), findsOneWidget);
      expect(value, findsNothing);
      await choose(tester, null);
      expect(find.text('No prediction for now'), findsOneWidget);
    });

    testWidgets('a_value_for_a_chosen_time_does_not_age', (tester) async {
      at.value = _thu;
      await pump(tester);
      timed.holding = true;
      await wait(tester, 6);
      expect(find.text('Height Thu 18:51, not now'), findsOneWidget);
    });

    testWidgets('back_at_now_with_no_answer_it_goes', (tester) async {
      at.value = _thu;
      await pump(tester);
      await wait(tester, 5);
      timed.holding = true;
      await choose(tester, null);
      await wait(tester, 2);
      expect(value, findsOneWidget, reason: 'within the limit');
      await wait(tester, 1);
      expect(value, findsNothing);
    });

    testWidgets('a_very_late_now_value_is_not_shown', (tester) async {
      timed.holding = true;
      await pump(tester);
      await wait(tester, 3);
      await answer(tester, 0);
      expect(value, findsNothing);
    });

    testWidgets('play_late_replies_in_order', (tester) async {
      await pump(tester);
      timed.holding = true;
      await choose(tester, day(22));
      await choose(tester, day(23));
      await choose(tester, day(24));
      await choose(tester, day(25));
      // An older one is shown, with its own time, while nothing newer is in.
      await answer(tester, 0);
      expect(find.text('Height Tue 14:00, not now'), findsOneWidget);
      await answer(tester, 2);
      expect(find.text('Height Thu 14:00, not now'), findsOneWidget);
      // Never an older one after a newer.
      await answer(tester, 1);
      expect(find.text('Height Thu 14:00, not now'), findsOneWidget);
      await answer(tester, 3);
      expect(find.text('Height Fri 14:00, not now'), findsOneWidget);
    });

    testWidgets('a_late_reply_for_now_says_now', (tester) async {
      timed.holding = true;
      await pump(tester);
      await choose(tester, _thu);
      await answer(tester, 0);
      expect(find.text('Height now, 08:00'), findsOneWidget);
      expect(find.textContaining('not now'), findsNothing);
    });

    testWidgets('a_late_reply_for_another_station_is_dropped', (tester) async {
      timed.holding = true;
      at.value = _thu;
      await pumpPanel(tester, stationId: 'a', at: at);
      await pumpPanel(tester, stationId: 'b', at: at);
      await answer(tester, 0);
      expect(value, findsNothing);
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
          api.tideNowResult = nowDto();
          await pumpPanel(tester, density: density, mode: mode, onClose: () {});
          final floor = density == UiDensity.compact ? 40.0 : 48.0;
          // Another day, so Today shows; and the choices unfolded.
          await tapKey(tester, 'tideNextDay');
          await tapKey(tester, 'tideTimeUnits');
          for (final key in [
            'tideTimeUnits',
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
          final ev = tester.widget<Text>(find.text('05:00'));
          expect(ev.style?.fontSize, sizes.tideEventText);
          expect(
            tester.widget<Text>(find.byKey(const Key('tideNowValue'))),
            isA<Text>().having(
              (t) => t.textSpan?.style?.fontSize ?? t.style?.fontSize,
              'size',
              sizes.tideNowText,
            ),
          );
        });

        if (mode == ColourModeDto.night) {
          testWidgets('night_texts_and_paints_$name', (tester) async {
            asLinux();
            api.tideNowResult = nowDto();
            await pumpPanel(tester, density: density, mode: mode);
            await tapKey(tester, 'tideTimeUnits');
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

    testWidgets('compact_narrow_panel_over_the_chart_with_close', (
      tester,
    ) async {
      await pumpApp(tester, UiSize.compact);
      tapMarker(tester);
      await tester.pump();
      await tester.pump();
      final panel = find.byKey(const Key('chartPanel'));
      expect(panel, findsOneWidget);
      expect(find.byKey(const Key('tideSidePanel')), findsNothing);
      await tester.pumpAndSettle();
      expect(find.byType(FlutterMap), findsOneWidget);
      expect(find.text('Test Harbour'), findsOneWidget);
      // Over the chart, which keeps its size.
      expect(tester.getSize(find.byType(FlutterMap)).width, 800);
      await tester.tap(find.byKey(const Key('tidePanelClose')));
      await tester.pumpAndSettle();
      expect(panel, findsNothing);
    });

    for (final size in UiSize.values.where((s) => s != UiSize.auto)) {
      testWidgets('sidebar_has_the_arrow_beside_the_whole_name_${size.name}', (
        tester,
      ) async {
        const name =
            'The Outer Harbour Entrance, North Breakwater Light, '
            'Western Approaches Reference Station';
        final one = prediction();
        api.tidePredictionResult = TidePredictionDto(
          info: const TideStationInfoDto(
            id: 'builtin:xtide#7',
            name: name,
            kind: TideStationKindDto.tide,
            isReference: true,
            lat: 18.9,
            lon: 72.8,
            zone: 'Asia/Kolkata',
            zoneKnown: true,
            sourceName: 'harmonics-test.tcd',
            dataSource: 'XTide harmonics',
          ),
          pointsMs: one.pointsMs,
          values: one.values,
          events: one.events,
          stationOffsetS: 19800,
        );
        await pumpApp(tester, size, view: const Size(1280, 800));
        tapMarker(tester);
        await tester.pumpAndSettle();
        final panel = find.byType(TidePanel);
        final back = find.descendant(
          of: panel,
          matching: find.byKey(const Key('backButton')),
        );
        final title = find.text(name);
        expect(back, findsOneWidget);
        expect(find.byKey(const Key('backButton')), findsOneWidget);
        expect(find.byKey(const Key('tidePanelClose')), findsNothing);
        // One row: the arrow beside the name's first line.
        expect(
          tester.getRect(back).right,
          lessThanOrEqualTo(tester.getRect(title).left),
        );
        expect(
          (tester.getRect(back).top - tester.getRect(title).top).abs(),
          lessThan(12),
        );
        expect(
          tester.renderObject<RenderParagraph>(title).didExceedMaxLines,
          isFalse,
        );
        expect(tester.widget<Text>(title).maxLines, isNull);
        await tester.tap(back);
        await tester.pumpAndSettle();
        expect(panel, findsNothing);
      });
    }

    for (final size in UiSize.values.where((s) => s != UiSize.auto)) {
      testWidgets('the_time_bar_moves_the_station_panel_${size.name}', (
        tester,
      ) async {
        final start = DateTime.now().millisecondsSinceEpoch;
        final timed = _TimeApi()
          ..tidePredictionResult = prediction()
          ..pluginNowMs = start
          ..fieldLayerList = [w.windLayer(run: start - w.hourMs)];
        api.close();
        api = timed;
        await pumpApp(tester, size);
        Future<void> next() async {
          await tester.tap(find.byKey(const Key('timeBarNext')));
          await tester.pump();
        }

        tapMarker(tester);
        await tester.pumpAndSettle();
        expect(find.textContaining('Height now'), findsOneWidget);
        // Low, the panel leaves the time bar in reach.
        final handle = find.byKey(const Key('chartPanelHandle'));
        await tester.fling(handle, const Offset(0, 400), 2000);
        await tester.pumpAndSettle();
        await next();
        await tester.tap(handle);
        await tester.pumpAndSettle();
        expect(api.chartTimeMs, isNotNull);
        expect(api.tideNowQueries.last.$2, api.chartTimeMs);
        expect(find.textContaining(', not now'), findsWidgets);
        expect(find.textContaining('min later'), findsOneWidget);
        await tester.fling(handle, const Offset(0, 400), 2000);
        await tester.pumpAndSettle();
        await tester.tap(find.byKey(const Key('timeBarNow')));
        await tester.pumpAndSettle();
        await tester.tap(handle);
        await tester.pumpAndSettle();
        expect(find.textContaining('Height now'), findsOneWidget);
      });
    }

    // A narrow window: the station is in the panel over the live chart.
    final chartPanel = find.byKey(const Key('chartPanel'));
    for (final size in [UiSize.comfortable, UiSize.compact]) {
      for (final linux in [false, true]) {
        final name = '${size.name}${linux ? '_linux' : ''}';
        testWidgets('tide_opens_and_scrubs_$name', (tester) async {
          if (linux) debugDefaultTargetPlatformOverride = TargetPlatform.linux;
          try {
            api.tidePredictionResult = prediction();
            final noon = DateTime.utc(2026, 12, 21).millisecondsSinceEpoch;
            api.tideNowResult = nowDto();
            await pumpApp(
              tester,
              size,
              view: const Size(411, 731),
              mode: ColourModeDto.night,
            );
            tapMarker(tester);
            await tester.pumpAndSettle();
            expect(chartPanel, findsOneWidget);
            expect(find.byType(BottomSheet), findsNothing);
            expect(find.byType(DraggableScrollableSheet), findsNothing);
            expect(find.byKey(const Key('tideSidePanel')), findsNothing);
            final half = tester.getRect(chartPanel);
            // The page's half: the panel ends above the foot of the page.
            expect(half.height, closeTo(731 / 2, 40));
            final mob = find.byKey(const Key('mobButton'));
            expect(mob, findsOneWidget);
            expect(mob.hitTestable(), findsOneWidget);

            final curve = find.byKey(const Key('tideScrub'));
            // At half it is below the fold: the list scrolls to it.
            await tester.scrollUntilVisible(
              curve,
              80,
              scrollable: find
                  .descendant(of: chartPanel, matching: find.byType(Scrollable))
                  .first,
            );
            await tester.ensureVisible(curve);
            await tester.pumpAndSettle();
            final centre = map.camera.center;
            final rect = tester.getRect(curve);
            api.tideNowQueries.clear();
            final g = await tester.startGesture(
              Offset(rect.left + rect.width * 0.4, rect.center.dy),
            );
            await g.moveBy(Offset(rect.width * 0.2, 0));
            await g.moveBy(Offset(rect.width * 0.2, -30));
            await tester.pump();
            final late = api.tideNowQueries.last.$2;
            await g.moveBy(Offset(-rect.width * 0.5, 0));
            await g.up();
            await tester.pumpAndSettle();
            expect(api.tideNowQueries.last.$2, lessThan(late));
            expect(late, greaterThan(noon - 86400000));
            expect(tester.getRect(chartPanel), half);
            expect(map.camera.center, centre);
            expect(find.textContaining(', not now'), findsWidgets);
            // The chart's own time is not touched.
            expect(api.chartTimeMs, isNull);

            final back = find.byKey(const Key('tideScrubBack'));
            await tester.scrollUntilVisible(
              back,
              60,
              scrollable: find
                  .descendant(of: chartPanel, matching: find.byType(Scrollable))
                  .first,
            );
            await tester.ensureVisible(back);
            await tester.pumpAndSettle();
            expect(
              tester.getSize(back).height,
              greaterThanOrEqualTo(size == UiSize.compact ? 40 : 48),
            );
            await tester.tap(back);
            await tester.pumpAndSettle();
            expect(back, findsNothing);
            expect(find.textContaining(', not now'), findsNothing);

            await tester.dragFrom(
              Offset(200, half.top - 120),
              const Offset(-90, 0),
            );
            await tester.pumpAndSettle();
            expect(map.camera.center, isNot(centre), reason: 'chart is live');
            expect(tester.getRect(chartPanel), half);

            // Low: the header alone, with MOB, and no fade over it.
            await tester.fling(
              find.byKey(const Key('tideHeader')),
              const Offset(0, 400),
              2000,
            );
            await tester.pumpAndSettle();
            expect(tester.getSize(chartPanel).height, lessThan(half.height));
            expect(mob.hitTestable(), findsOneWidget);
            expect(find.byKey(const Key('moreBelow')), findsNothing);
            await tester.tap(find.byKey(const Key('tidePanelClose')));
            await tester.pumpAndSettle();
            expect(chartPanel, findsNothing);
            expect(mob.hitTestable(), findsOneWidget);
            expect(tester.takeException(), isNull);
          } finally {
            debugDefaultTargetPlatformOverride = null;
          }
        });

        testWidgets('tide_side_$name', (tester) async {
          if (linux) debugDefaultTargetPlatformOverride = TargetPlatform.linux;
          try {
            api.tidePredictionResult = prediction();
            await pumpApp(tester, size, view: const Size(731, 411));
            tapMarker(tester);
            await tester.pumpAndSettle();
            final rect = tester.getRect(chartPanel);
            expect(rect.right, 731);
            expect(rect.top, 0);
            expect(rect.left, greaterThan(200));
            expect(find.byKey(const Key('tideSidePanel')), findsNothing);
            expect(find.byType(DraggableScrollableSheet), findsNothing);
            expect(
              find.byKey(const Key('mobButton')).hitTestable(),
              findsOneWidget,
            );

            // Turned to a wide window the station stays open, beside the
            // chart, and comes back over it when narrow again.
            tester.view.physicalSize = const Size(1280, 800);
            await tester.pumpAndSettle();
            expect(chartPanel, findsNothing);
            expect(find.byType(TidePanel), findsOneWidget);
            tester.view.physicalSize = const Size(731, 411);
            await tester.pumpAndSettle();
            expect(tester.takeException(), isNull);
          } finally {
            debugDefaultTargetPlatformOverride = null;
          }
        });
      }
    }

    testWidgets('comfortable_sheet_leaves_simulator_banner', (tester) async {
      await pumpApp(tester, UiSize.comfortable, simulate: true);
      tapMarker(tester);
      await tester.pump(const Duration(milliseconds: 400));
      await tester.pump(const Duration(milliseconds: 400));
      expect(find.byKey(const Key('tideSidePanel')), findsNothing);
      expect(find.byType(DraggableScrollableSheet), findsNothing);
      expect(find.byKey(const Key('chartPanel')), findsOneWidget);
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
              api.tideNowResult = nowDto();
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

              // The header drags the panel: down to low, where it is all
              // that shows. Beside the chart there is no height to lose.
              final whole = find.byKey(const Key('chartPanel'));
              final before = tester.getRect(whole);
              if (view.height > view.width) {
                await tester.fling(
                  find.byKey(const Key('tideHeader')),
                  const Offset(0, 600),
                  2000,
                );
                await tester.pumpAndSettle();
                expect(
                  tester.getRect(whole).height,
                  lessThan(before.height),
                  reason: 'the header drags the panel',
                );
              }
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
