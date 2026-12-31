// SPDX-License-Identifier: GPL-3.0-or-later

// Tide and current markers on the chart: thinning, size floors, taps, the
// zoom limit, the Menu switch, night colours, and the refresh rules
// (debounce, stale replies dropped, no overlapping fetches).

import 'dart:async';
import 'dart:math' as math;

import 'package:dhruva/app.dart';
import 'package:dhruva/engine/engine_api.dart';
import 'package:dhruva/settings/ui_prefs.dart';
import 'package:dhruva/theme.dart';
import 'package:dhruva/tides/tide_layer.dart';
import 'package:dhruva/tides/tide_prefs.dart';
import 'package:dhruva/tides/tide_refresh.dart';

import 'dart:ui' show PictureRecorder;

import 'package:flutter/foundation.dart';
import 'package:flutter_map/flutter_map.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:latlong2/latlong.dart';
import 'package:material_ui/material_ui.dart';

import 'package:dhruva_fakes/fake_engine_api.dart';

import 'plugins/weather_support.dart' as w;

import 'helpers/open_settings_row.dart';

TideStationStateDto station(
  String id,
  double lat,
  double lon, {
  TideStationKindDto kind = TideStationKindDto.tide,
  double? dir,
  bool slack = false,
  double value = 1.0,
  double level = 0.6,
  String? error,
}) => TideStationStateDto(
  info: TideStationInfoDto(
    id: id,
    name: 'Station $id',
    kind: kind,
    isReference: true,
    lat: lat,
    lon: lon,
    zone: 'UTC',
    zoneKnown: true,
    sourceName: 'test',
    dataSource: 'test',
  ),
  value: value,
  rising: true,
  levelFraction: level,
  directionDeg: dir,
  slack: slack,
  error: error,
);

/// Night rule: red on black, no white, no blue (0..255 values).
bool nightOk(Color c) {
  final r = c.r * 255;
  final g = c.g * 255;
  final b = c.b * 255;
  return g <= r * 0.2 + 1 && b <= r * 0.2 + 1;
}

const _view = TideView(south: 10, west: 70, north: 20, east: 80, zoom: 9);

/// An engine whose station fetches finish when the test says so.
class SlowApi extends FakeEngineApi {
  final pending = <Completer<List<TideStationStateDto>>>[];

  @override
  Future<List<TideStationStateDto>> tideStationsIn(
    double south,
    double west,
    double north,
    double east,
    int atMs,
    int max,
  ) {
    tideStationQueries.add((south, west, north, east, atMs, max));
    final c = Completer<List<TideStationStateDto>>();
    pending.add(c);
    return c.future;
  }
}

class _MemStore implements TidePrefsStore {
  final saved = <TidePrefs>[];
  @override
  Future<void> save(TidePrefs prefs) async => saved.add(prefs);
}

void main() {
  group('thinStations', () {
    Offset toScreen(double lat, double lon) => Offset(lon, lat);

    test('keeps_first_of_two_close', () {
      final a = station('a', 10, 10);
      final b = station('b', 10, 30);
      final out = thinStations([a, b], toScreen, 48);
      expect(out.map((s) => s.info.id), ['a']);
    });

    test('keeps_both_when_far', () {
      final a = station('a', 10, 10);
      final b = station('b', 10, 100);
      expect(thinStations([a, b], toScreen, 48).length, 2);
    });

    test('earlier_wins_even_if_later_is_between', () {
      final list = [
        station('a', 0, 0),
        station('b', 0, 40),
        station('c', 0, 80),
      ];
      // b is dropped (near a); c is 80 from a so it stays.
      expect(thinStations(list, toScreen, 48).map((s) => s.info.id), [
        'a',
        'c',
      ]);
    });
  });

  test('formatHeight', () {
    expect(formatHeight(1.234, HeightUnit.metres), '1.23 m');
    expect(formatHeight(1.0, HeightUnit.feet), '3.3 ft');
    expect(formatHeight(-0.5, HeightUnit.metres), '-0.50 m');
  });

  group('refresh', () {
    late SlowApi api;
    late TidePrefsController prefs;
    late TideStationsController c;
    final now = DateTime.utc(2026, 12, 21, 12);

    setUp(() {
      api = SlowApi();
      prefs = TidePrefsController();
    });

    // Built inside the test, so its timers run on the test's fake time.
    TideStationsController make() =>
        c = TideStationsController(api: api, prefs: prefs, now: () => now);

    tearDown(() => api.close());

    testWidgets('debounce_300ms_after_map_stops', (tester) async {
      make();
      c.viewChanged(_view);
      await tester.pump(const Duration(milliseconds: 200));
      c.viewChanged(_view);
      await tester.pump(const Duration(milliseconds: 200));
      expect(api.tideStationQueries, isEmpty, reason: 'still moving');
      await tester.pump(const Duration(milliseconds: 150));
      expect(api.tideStationQueries.length, 1);
      final q = api.tideStationQueries.single;
      expect(q.$1, 10);
      expect(q.$4, 80);
      expect(q.$5, now.millisecondsSinceEpoch);
      expect(q.$6, 300);
      api.pending.single.complete([station('a', 15, 75)]);
      await tester.pump();
      expect(c.stations.single.info.id, 'a');
      c.dispose();
    });

    testWidgets('reply_for_older_view_is_dropped', (tester) async {
      make();
      c.viewChanged(_view);
      await tester.pump(const Duration(milliseconds: 300));
      expect(api.pending.length, 1);
      // The map moves while the first fetch runs.
      c.viewChanged(
        const TideView(south: 30, west: 0, north: 40, east: 10, zoom: 9),
      );
      api.pending[0].complete([station('old', 15, 75)]);
      await tester.pump();
      expect(c.stations, isEmpty, reason: 'old view reply dropped');
      await tester.pump(const Duration(milliseconds: 300));
      expect(api.pending.length, 2);
      api.pending[1].complete([station('new', 35, 5)]);
      await tester.pump();
      expect(c.stations.single.info.id, 'new');
      c.dispose();
    });

    testWidgets('no_second_fetch_while_one_runs', (tester) async {
      make();
      c.viewChanged(_view);
      await tester.pump(const Duration(milliseconds: 300));
      expect(api.pending.length, 1);
      c.refreshNow();
      c.refreshNow();
      c.refreshNow();
      await tester.pump();
      expect(api.pending.length, 1, reason: 'one fetch at a time');
      api.pending[0].complete([station('a', 15, 75)]);
      await tester.pump();
      expect(api.pending.length, 2, reason: 'once more for the dirty view');
      expect(c.stations, isEmpty, reason: 'the first reply is stale');
      api.pending[1].complete([station('b', 15, 75)]);
      await tester.pump();
      expect(api.pending.length, 2);
      expect(c.stations.single.info.id, 'b');
      c.dispose();
    });

    testWidgets('every_five_minutes', (tester) async {
      make();
      c.viewChanged(_view);
      await tester.pump(const Duration(milliseconds: 300));
      api.pending[0].complete([]);
      await tester.pump(const Duration(minutes: 5));
      expect(api.pending.length, 2);
      c.dispose();
    });

    testWidgets('no_fetch_below_zoom_7_or_when_off', (tester) async {
      make();
      c.viewChanged(
        const TideView(south: 10, west: 70, north: 20, east: 80, zoom: 6.5),
      );
      await tester.pump(const Duration(minutes: 6));
      expect(api.tideStationQueries, isEmpty);
      prefs.value = prefs.value.copyWith(layerOn: false);
      c.viewChanged(_view);
      await tester.pump(const Duration(minutes: 6));
      expect(api.tideStationQueries, isEmpty);
      prefs.value = prefs.value.copyWith(layerOn: true);
      await tester.pump();
      expect(api.pending.length, 1, reason: 'switching on fetches');
      c.dispose();
    });

    testWidgets('timer_runs_only_while_on', (tester) async {
      make();
      c.viewChanged(_view);
      await tester.pump(const Duration(milliseconds: 300));
      api.pending[0].complete([]);
      await tester.pump();
      prefs.value = prefs.value.copyWith(layerOn: false);
      await tester.pump();
      expect(tester.binding.hasScheduledFrame, isFalse);
      // No periodic timer pending: nothing fires in 10 minutes.
      await tester.pump(const Duration(minutes: 10));
      expect(api.pending.length, 1);
      prefs.value = prefs.value.copyWith(layerOn: true);
      await tester.pump();
      expect(api.pending.length, 2);
      api.pending[1].complete([]);
      await tester.pump(const Duration(minutes: 5));
      expect(api.pending.length, 3, reason: 'timer back on');
      c.dispose();
    });

    testWidgets('view_changed_after_dispose_is_ignored', (tester) async {
      make();
      c.dispose();
      c.viewChanged(_view);
      await tester.pump(const Duration(minutes: 1));
      expect(api.tideStationQueries, isEmpty);
    });

    testWidgets('failed_fetch_keeps_markers', (tester) async {
      make();
      c.viewChanged(_view);
      await tester.pump(const Duration(milliseconds: 300));
      api.pending[0].complete([station('a', 15, 75)]);
      await tester.pump();
      c.refreshNow();
      api.pending[1].completeError(StateError('boom'));
      await tester.pump();
      expect(c.stations.single.info.id, 'a');
      c.dispose();
    });
  });

  group('stale markers', () {
    testWidgets('failed_fetch_clears_markers_older_than_5_minutes', (
      tester,
    ) async {
      final api = SlowApi();
      addTearDown(api.close);
      final prefs = TidePrefsController();
      var t = DateTime.utc(2026, 12, 21, 12);
      final c = TideStationsController(api: api, prefs: prefs, now: () => t);
      c.viewChanged(_view);
      await tester.pump(const Duration(milliseconds: 300));
      api.pending[0].complete([station('a', 15, 75)]);
      await tester.pump();
      expect(c.stations.single.info.id, 'a');
      // A failure soon after a good fetch keeps the markers.
      t = t.add(const Duration(minutes: 4));
      c.refreshNow();
      api.pending[1].completeError(StateError('boom'));
      await tester.pump();
      expect(c.stations.single.info.id, 'a');
      // A failure when the last good fetch is older than 5 minutes clears
      // them, so no stale current arrow stays up.
      t = t.add(const Duration(minutes: 2));
      var notified = 0;
      c.addListener(() => notified++);
      c.refreshNow();
      api.pending[2].completeError(StateError('boom'));
      await tester.pump();
      expect(c.stations, isEmpty);
      expect(notified, 1);
      // A good fetch brings them back.
      c.refreshNow();
      api.pending[3].complete([station('b', 15, 75)]);
      await tester.pump();
      expect(c.stations.single.info.id, 'b');
      c.dispose();
    });
  });

  group('the chosen time', () {
    const t1 = 1800000000000, t2 = 1800003600000, t3 = 1800007200000;
    late SlowApi api;
    late TidePrefsController prefs;
    late ValueNotifier<int?> at;
    late DateTime clock;

    setUp(() {
      api = SlowApi();
      prefs = TidePrefsController();
      at = ValueNotifier(null);
      clock = DateTime.utc(2026, 12, 21, 12);
    });
    tearDown(() => api.close());

    List<int> asked() => [for (final q in api.tideStationQueries) q.$5];
    String? shown(TideStationsController c) =>
        c.stations.isEmpty ? null : c.stations.single.info.id;

    /// Markers read and shown for the time [at] has now.
    Future<TideStationsController> started(WidgetTester tester) async {
      final c = TideStationsController(
        api: api,
        prefs: prefs,
        now: () => clock,
        at: at,
      );
      addTearDown(c.dispose);
      c.viewChanged(_view);
      await tester.pump(const Duration(milliseconds: 300));
      api.pending.last.complete([station('first', 15, 75)]);
      await tester.pump();
      expect(shown(c), 'first');
      return c;
    }

    Future<void> reply(WidgetTester tester, int i, String id) async {
      api.pending[i].complete([station(id, 15, 75)]);
      await tester.pump();
    }

    Future<void> fail(WidgetTester tester, int i) async {
      api.pending[i].completeError(StateError('boom'));
      await tester.pump();
    }

    testWidgets('is asked for at once, and now again after', (tester) async {
      final c = await started(tester);
      expect(asked(), [clock.millisecondsSinceEpoch]);
      at.value = t1;
      expect(asked().last, t1);
      await reply(tester, 1, 'later');
      expect(shown(c), 'later');
      at.value = null;
      expect(asked().last, clock.millisecondsSinceEpoch);
    });

    testWidgets('play: a slow reply is still shown, then the newest is read', (
      tester,
    ) async {
      final c = await started(tester);
      at.value = t1;
      at.value = t2;
      expect(api.pending, hasLength(2), reason: 'one fetch at a time');
      await reply(tester, 1, 'one');
      expect(shown(c), 'one', reason: 'a slow device must still update');
      expect(asked().last, t2);
      at.value = t3;
      await reply(tester, 2, 'two');
      expect(shown(c), 'two');
      expect(asked().last, t3);
    });

    testWidgets('a reply for an older view is still dropped', (tester) async {
      final c = await started(tester);
      at.value = t1;
      c.viewChanged(
        const TideView(south: 30, west: 0, north: 40, east: 10, zoom: 9),
      );
      await reply(tester, 1, 'old view');
      expect(shown(c), 'first');
      await tester.pump(const Duration(milliseconds: 300));
    });

    // Another time's current arrow must never stay.
    for (final (name, from, to) in [
      ('now to a chosen time', null, t1),
      ('one chosen time to another', t1, t2),
      ('a chosen time back to now', t1, null),
    ]) {
      testWidgets('a failed read clears the markers: $name', (tester) async {
        at.value = from;
        final c = await started(tester);
        at.value = to;
        await fail(tester, 1);
        expect(c.stations, isEmpty);
      });
    }

    testWidgets('a slow reply, then a failure: the older markers go', (
      tester,
    ) async {
      final c = await started(tester);
      at.value = t1;
      at.value = t2;
      await reply(tester, 1, 'one');
      await fail(tester, 2);
      expect(c.stations, isEmpty);
    });

    testWidgets('a failure for an older view clears another time too', (
      tester,
    ) async {
      final c = await started(tester);
      at.value = t1;
      c.viewChanged(_view);
      await fail(tester, 1);
      expect(c.stations, isEmpty);
      await tester.pump(const Duration(milliseconds: 300));
    });

    testWidgets('a failure for the same chosen time keeps them 5 minutes', (
      tester,
    ) async {
      at.value = t1;
      final c = await started(tester);
      clock = clock.add(const Duration(minutes: 4));
      c.refreshNow();
      await fail(tester, 1);
      expect(shown(c), 'first');
      clock = clock.add(const Duration(minutes: 2));
      c.refreshNow();
      await fail(tester, 2);
      expect(c.stations, isEmpty);
    });

    testWidgets('a reply for a chosen time is not shown at now', (
      tester,
    ) async {
      final c = await started(tester);
      at.value = t1;
      at.value = null;
      await reply(tester, 1, 'later');
      expect(shown(c), 'first');
      await reply(tester, 2, 'now');
      expect(shown(c), 'now');
    });

    testWidgets('zoomed out, the markers of another time are forgotten', (
      tester,
    ) async {
      final c = await started(tester);
      c.viewChanged(
        const TideView(south: 10, west: 70, north: 20, east: 80, zoom: 5),
      );
      at.value = t1;
      expect(c.stations, isEmpty);
      await tester.pump(const Duration(milliseconds: 300));
    });

    testWidgets('a disposed controller stops listening', (tester) async {
      final c = TideStationsController(
        api: api,
        prefs: prefs,
        now: () => clock,
        at: at,
      );
      c.viewChanged(_view);
      c.dispose();
      at.value = t1;
      await tester.pump(const Duration(seconds: 1));
      expect(api.tideStationQueries, isEmpty);
    });
  });

  group('bad numbers', () {
    test('level_nan_is_zero_and_clamped', () {
      expect(TideMarkerPainter.safeLevel(double.nan), 0.0);
      expect(TideMarkerPainter.safeLevel(double.infinity), 1.0);
      expect(TideMarkerPainter.safeLevel(-3), 0.0);
      expect(TideMarkerPainter.safeLevel(0.4), 0.4);
    });

    test('arrow_fraction_nan_and_infinite', () {
      expect(TideMarkerPainter.arrowFraction(double.nan), 0.35);
      expect(TideMarkerPainter.arrowFraction(double.infinity), 1.0);
      expect(TideMarkerPainter.arrowFraction(double.negativeInfinity), 1.0);
    });

    test('dot_for_nan_direction_or_speed', () {
      const colors = DhruvaColors(
        boat: Color(0xFFB00000),
        boatOutline: Color(0xFF000000),
        panel: Color(0xFF000000),
        stale: Color(0xFF555555),
        bannerBackground: Color(0xFF000000),
        bannerText: Color(0xFFB00000),
        warning: Color(0xFFFF0000),
        mob: Color(0xFFB00000),
        onMob: Color(0xFF000000),
        alarmBackground: Color(0xFF000000),
        alarmText: Color(0xFFB00000),
        alarmButtonBackground: Color(0xFF000000),
        alarmButtonText: Color(0xFFB00000),
        alarmSilenceBackground: Color(0xFFB00000),
        alarmSilenceText: Color(0xFFB00000),
        tideCurve: Color(0xFFB00000),
        tideFill: Color(0x33B00000),
        tideNow: Color(0xFFB00000),
        tideMarker: Color(0xFFB00000),
        tideMarkerOutline: Color(0xFF000000),
        tidePast: Color(0xFF000000),
        currentMarker: Color(0xFFB00000),
      );
      TideMarkerPainter p(TideStationStateDto s) =>
          TideMarkerPainter(station: s, colors: colors);
      const k = TideStationKindDto.current;
      expect(p(station('a', 0, 0, kind: k, dir: 90)).drawsDot, isFalse);
      expect(p(station('a', 0, 0, kind: k, dir: double.nan)).drawsDot, isTrue);
      expect(
        p(station('a', 0, 0, kind: k, dir: 90, value: double.nan)).drawsDot,
        isTrue,
      );
      // A station with an error draws a dot, tide or current.
      final bad = station(
        'a',
        0,
        0,
        value: double.nan,
        level: double.nan,
        error: 'No prediction: x',
      );
      expect(p(bad).drawsDot, isTrue);
      expect(p(bad).hasError, isTrue);
      expect(p(station('a', 0, 0)).hasError, isFalse);
      final cur = station(
        'a',
        0,
        0,
        kind: k,
        dir: 90,
        error: 'No prediction: x',
      );
      expect(p(cur).drawsDot, isTrue);
      // Painting any of them does not throw.
      for (final s in [bad, cur]) {
        final rec = PictureRecorder();
        p(s).paint(Canvas(rec), const Size(48, 48));
        rec.endRecording();
      }
      for (final s in [
        station('a', 0, 0, kind: k, dir: 90, value: double.infinity),
        station('a', 0, 0, kind: k, dir: 90, value: double.nan),
        station('a', 0, 0, kind: k, dir: double.nan),
        station('a', 0, 0, value: double.nan, level: double.nan),
        station('a', 0, 0, level: double.infinity),
      ]) {
        final rec = PictureRecorder();
        p(s).paint(Canvas(rec), const Size(48, 48));
        rec.endRecording();
      }
    });
  });

  group('layer', () {
    late FakeEngineApi api;
    late MapController map;
    late TidePrefsController prefs;
    late TideStationsController c;
    late List<String> tapped;

    setUp(() {
      api = FakeEngineApi();
      map = MapController();
      prefs = TidePrefsController();
      tapped = [];
      c = TideStationsController(
        api: api,
        prefs: prefs,
        now: () => DateTime.utc(2026, 12, 21, 12),
      );
      api.tideStates = [
        station('t1', 18.9, 72.8),
        station('t2', 18.9, 72.8001), // under t1: thinned away
        station(
          'e1',
          18.87,
          72.8,
          value: double.nan,
          level: double.nan,
          error: 'No prediction: outside the years of the tables',
        ),
        station(
          'c3',
          18.93,
          72.8,
          kind: TideStationKindDto.current,
          value: 1.5,
        ),
        station(
          'c1',
          18.95,
          72.8,
          kind: TideStationKindDto.current,
          dir: 90,
          value: 2.0,
        ),
        station(
          'c2',
          18.85,
          72.8,
          kind: TideStationKindDto.current,
          slack: true,
          value: 0,
        ),
      ];
    });
    tearDown(() {
      c.dispose();
      api.close();
    });

    Future<void> pumpLayer(
      WidgetTester tester,
      UiDensity density, {
      ColourModeDto mode = ColourModeDto.day,
      double zoom = 12.5,
    }) async {
      tester.view.physicalSize = const Size(800, 1200);
      tester.view.devicePixelRatio = 1;
      addTearDown(tester.view.reset);
      await tester.pumpWidget(
        MaterialApp(
          theme: DhruvaTheme.of(mode, density: density),
          home: FlutterMap(
            mapController: map,
            options: MapOptions(
              initialCenter: const LatLng(18.9, 72.8),
              initialZoom: zoom,
            ),
            children: [TideStationsLayer(controller: c, onTap: tapped.add)],
          ),
        ),
      );
      c.viewChanged(
        TideView(south: 18, west: 72, north: 20, east: 73, zoom: zoom),
      );
      await tester.pump(const Duration(milliseconds: 300));
      await tester.pump();
    }

    for (final linux in [false, true]) {
      for (final density in UiDensity.values) {
        final name = '${density.name}${linux ? '_on_linux' : ''}';
        final sizes = DhruvaSizes.forDensity(density);

        void asLinux() {
          if (!linux) return;
          debugDefaultTargetPlatformOverride = TargetPlatform.linux;
          addTearDown(() => debugDefaultTargetPlatformOverride = null);
        }

        testWidgets('marker_tap_box_$name', (tester) async {
          asLinux();
          await pumpLayer(tester, density);
          final box = find.byKey(const Key('tide_t1'));
          expect(box, findsOneWidget);
          final size = tester.getSize(box);
          final min = density == UiDensity.compact ? 40.0 : 48.0;
          expect(size.width, greaterThanOrEqualTo(min));
          expect(size.height, greaterThanOrEqualTo(min));
          expect(size.width, sizes.tideMarker);
        });

        // Zoomed out, markers get smaller and fewer; the tap box does not.
        for (final (zoom, shrink, kept) in const [
          (13.0, 1.0, 6),
          (12.0, 1.0, 6),
          (10.5, 0.775, 4),
          (9.0, 0.55, 3),
          (8.0, 0.55, 3),
        ]) {
          testWidgets('zoom_${zoom}_size_and_crowd_$name', (tester) async {
            asLinux();
            // Twelve stations in a row, 0.6 of a tap box apart on screen.
            final perDegree = 256 * math.pow(2, zoom) / 360;
            api.tideStates = [
              for (var i = 0; i < 12; i++)
                station(
                  's$i',
                  18.9,
                  72.8 + (i - 5.5) * 0.6 * sizes.tideMarker / perDegree,
                ),
            ];
            await pumpLayer(tester, density, zoom: zoom);
            expect(
              find.byWidgetPredicate(
                (w) => w is CustomPaint && w.painter is TideMarkerPainter,
              ),
              findsNWidgets(kept),
            );
            final box = find.byKey(const Key('tide_s0'));
            expect(tester.getSize(box), Size.square(sizes.tideMarker));
            final paint = find.descendant(
              of: box,
              matching: find.byType(CustomPaint),
            );
            expect(
              tester.getSize(paint).width,
              closeTo(sizes.tideMarker * shrink, 0.01),
            );
            expect(
              tester.getSize(paint).height,
              closeTo(sizes.tideMarker * shrink, 0.01),
            );
            expect(tester.getCenter(paint), tester.getCenter(box));
            await tester.tapAt(tester.getTopLeft(box) + const Offset(1, 1));
            await tester.pump();
            expect(tapped, ['s0']);
          });
        }

        testWidgets('tap_calls_on_tap_with_id_$name', (tester) async {
          asLinux();
          await pumpLayer(tester, density);
          await tester.tap(find.byKey(const Key('tide_c1')));
          await tester.pump();
          expect(tapped, ['c1']);
        });
      }
    }

    testWidgets('close_stations_are_thinned', (tester) async {
      await pumpLayer(tester, UiDensity.comfortable);
      expect(find.byKey(const Key('tide_t1')), findsOneWidget);
      expect(find.byKey(const Key('tide_t2')), findsNothing);
    });

    testWidgets('nothing_below_zoom_7', (tester) async {
      await pumpLayer(tester, UiDensity.comfortable, zoom: 6);
      expect(find.byKey(const Key('tide_t1')), findsNothing);
      map.move(const LatLng(18.9, 72.8), 7);
      await tester.pump(const Duration(milliseconds: 400));
      c.viewChanged(
        const TideView(south: 18, west: 72, north: 20, east: 73, zoom: 7),
      );
      await tester.pump(const Duration(milliseconds: 300));
      await tester.pump();
      expect(find.byKey(const Key('tide_t1')), findsOneWidget);
    });

    testWidgets('speed_text_only_from_zoom_12', (tester) async {
      await pumpLayer(tester, UiDensity.comfortable, zoom: 11);
      expect(find.byKey(const Key('tide_speed_c1')), findsNothing);
      map.move(const LatLng(18.9, 72.8), 12);
      await tester.pump(const Duration(milliseconds: 400));
      expect(find.byKey(const Key('tide_speed_c1')), findsOneWidget);
      expect(find.text('2.0 kn'), findsOneWidget);
      // Slack: a dot, no speed.
      expect(find.byKey(const Key('tide_speed_c2')), findsNothing);
    });

    testWidgets('error_station_marker_still_taps', (tester) async {
      await pumpLayer(tester, UiDensity.comfortable);
      expect(find.byKey(const Key('tide_e1')), findsOneWidget);
      await tester.tap(find.byKey(const Key('tide_e1')));
      await tester.pump();
      expect(tapped, ['e1']);
    });

    testWidgets('current_without_direction_shows_speed_only', (tester) async {
      await pumpLayer(tester, UiDensity.comfortable, zoom: 12.5);
      expect(find.byKey(const Key('tide_speed_c3')), findsOneWidget);
      expect(find.text('1.5 kn'), findsOneWidget);
      // An error station has no speed text.
      expect(find.byKey(const Key('tide_speed_e1')), findsNothing);
    });

    testWidgets('off_hides_layer', (tester) async {
      await pumpLayer(tester, UiDensity.comfortable);
      prefs.value = prefs.value.copyWith(layerOn: false);
      await tester.pump();
      expect(find.byKey(const Key('tide_t1')), findsNothing);
    });

    for (final density in UiDensity.values) {
      testWidgets('night_markers_not_bright_or_blue_${density.name}', (
        tester,
      ) async {
        await pumpLayer(tester, density, mode: ColourModeDto.night);
        final painters = tester
            .widgetList<CustomPaint>(find.byType(CustomPaint))
            .map((w) => w.painter)
            .whereType<TideMarkerPainter>()
            .toList();
        expect(painters.length, greaterThanOrEqualTo(3));
        final colours = [for (final p in painters) ...p.colours];
        // The speed text, as drawn (merged style), with its background.
        final speed = find.descendant(
          of: find.byKey(const Key('tide_speed_c1')),
          matching: find.byType(RichText),
        );
        expect(speed, findsOneWidget);
        final style = tester.widget<RichText>(speed).text.style!;
        expect(style.backgroundColor, isNotNull);
        final all = [...colours, style.color!, style.backgroundColor!];
        for (final col in all) {
          expect(nightOk(col), isTrue, reason: '$col is not night-safe');
        }
        // What paint() really uses is exactly what `colours` lists.
        for (final p in painters) {
          expect(p.colours, isNotEmpty);
        }
      });
    }
  });

  group('chart screen', () {
    late FakeEngineApi api;
    late MapController map;
    setUp(() {
      api = FakeEngineApi();
      map = MapController();
      api.tideStates = [station('t1', 18.9, 72.8)];
    });
    tearDown(() => api.close());

    Future<TidePrefsController> pumpApp(
      WidgetTester tester, {
      TidePrefsController? prefs,
    }) async {
      tester.view.physicalSize = const Size(800, 1200);
      tester.view.devicePixelRatio = 1;
      addTearDown(tester.view.reset);
      final p = prefs ?? TidePrefsController();
      await tester.pumpWidget(
        DhruvaApp(
          api: api,
          mapController: map,
          tidePrefs: p,
          initialSize: UiSize.comfortable,
        ),
      );
      await tester.pump(const Duration(milliseconds: 100));
      map.move(const LatLng(18.9, 72.8), 9);
      await tester.pump(const Duration(milliseconds: 400));
      await tester.pump();
      return p;
    }

    testWidgets('markers_shown_after_map_stops', (tester) async {
      await pumpApp(tester);
      expect(api.tideStationQueries, isNotEmpty);
      expect(find.byKey(const Key('tide_t1')), findsOneWidget);
    });

    testWidgets('settings_switch_hides_layer_and_is_saved', (tester) async {
      final store = _MemStore();
      final prefs = TidePrefsController(store: store);
      await pumpApp(tester, prefs: prefs);
      await tester.tap(find.byKey(const Key('menuButton')));
      await tester.pumpAndSettle();
      await tester.tap(find.byKey(const Key('menuPlace_settings')));
      await tester.pumpAndSettle();
      await openSettingsRow(tester, 'tides');
      await tester.tap(find.byKey(const Key('tidesLayerSwitch')));
      await tester.pumpAndSettle();
      expect(prefs.value.layerOn, isFalse);
      expect(store.saved.single.layerOn, isFalse);
      // Back to the chart: it took effect at once.
      tester
          .state<NavigatorState>(find.byType(Navigator).first)
          .popUntil((r) => r.isFirst);
      await tester.pumpAndSettle();
      expect(find.byKey(const Key('tide_t1')), findsNothing);
    });

    testWidgets('the_time_bar_moves_the_markers', (tester) async {
      final start = DateTime.now().millisecondsSinceEpoch;
      api.pluginNowMs = start;
      api.fieldLayerList = [w.windLayer(run: start - w.hourMs)];
      await pumpApp(tester);
      expect(api.tideStationQueries.last.$5, greaterThanOrEqualTo(start));
      await tester.tap(find.byKey(const Key('timeBarNext')));
      await tester.pump();
      expect(api.chartTimeMs, isNotNull);
      expect(api.tideStationQueries.last.$5, api.chartTimeMs);
      await tester.tap(find.byKey(const Key('timeBarNow')));
      await tester.pump();
      expect(api.chartTimeMs, isNull);
      expect(api.tideStationQueries.last.$5, greaterThanOrEqualTo(start));
      expect(
        api.tideStationQueries.last.$5,
        lessThanOrEqualTo(DateTime.now().millisecondsSinceEpoch),
      );
      expect(find.byKey(const Key('tide_t1')), findsOneWidget);
    });

    testWidgets('tides_changed_refreshes', (tester) async {
      await pumpApp(tester);
      final before = api.tideStationQueries.length;
      expect(before, greaterThan(0));
      api.emit(const EngineEventDto(kind: EngineEventKind.tidesChanged));
      await tester.pump();
      await tester.pump();
      expect(api.tideStationQueries.length, before + 1);
    });
  });
}
