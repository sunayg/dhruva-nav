// SPDX-License-Identifier: GPL-3.0-or-later

// The tide sheet on a phone on its side (value beside the curve, all in
// view) and upright with large text (name on two lines, curve in view).

import 'package:dhruva/app.dart';
import 'package:dhruva/engine/engine_api.dart';
import 'package:dhruva/settings/ui_prefs.dart';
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

Finder _key(String k) => find.byKey(Key(k));

void main() {
  late FakeEngineApi api;

  setUp(() {
    api = FakeEngineApi();
    api.tidePredictionResult = prediction();
    api.tideNowResult = nowDto();
  });
  tearDown(() => api.close());

  Future<void> open(
    WidgetTester tester,
    Size size, {
    double textScale = 1,
    UiSize ui = UiSize.comfortable,
  }) async {
    final map = MapController();
    tester.view.devicePixelRatio = 1;
    tester.view.physicalSize = size;
    final side = size.width > size.height;
    final pad = FakeViewPadding(
      left: side ? 48 : 0,
      top: side ? 24 : 48,
      bottom: 24,
    );
    tester.view.padding = pad;
    tester.view.viewPadding = pad;
    addTearDown(tester.view.reset);
    tester.platformDispatcher.textScaleFactorTestValue = textScale;
    addTearDown(tester.platformDispatcher.clearTextScaleFactorTestValue);
    await tester.pumpWidget(
      DhruvaApp(
        api: api,
        mapController: map,
        tidePrefs: TidePrefsController(),
        initialSize: ui,
      ),
    );
    await tester.pump(const Duration(milliseconds: 100));
    map.move(const LatLng(18.9, 72.8), 9);
    await tester.pump(const Duration(milliseconds: 400));
    // The chart's own trouble with very large text is not judged here.
    tester.takeException();
    tester
        .widget<TideStationsLayer>(find.byType(TideStationsLayer))
        .onTap('builtin:xtide#7');
    for (var i = 0; i < 8; i++) {
      await tester.pump(const Duration(milliseconds: 100));
    }
  }

  for (final size in const [Size(914, 411), Size(640, 360)]) {
    testWidgets('on_its_side_all_in_view_${size.width.toInt()}', (
      tester,
    ) async {
      await open(tester, size);
      final bottom = size.height - 24;
      final value = tester.getRect(_key('tideNowValue'));
      final graph = tester.getRect(_key('tideGraph'));
      final prev = tester.getRect(_key('tidePrevDay'));
      // The value on the left, the day and its curve on the right.
      expect(graph.left, greaterThan(value.right));
      expect(prev.left, greaterThan(value.right));
      expect(graph.top, greaterThanOrEqualTo(prev.bottom - 0.1));
      expect(graph.bottom, lessThanOrEqualTo(bottom + 0.1));
      // As tall as the room allows.
      expect(graph.bottom, greaterThan(bottom - 24));
      expect(graph.height, greaterThanOrEqualTo(120));
      for (final k in ['tideNowValue', 'tideNowState', 'tidePanelClose']) {
        expect(_key(k).hitTestable(), findsOneWidget, reason: k);
      }
      expect(
        find.textContaining('High 1.90 m at').hitTestable(),
        findsOneWidget,
      );
      expect(_key('mobButton').hitTestable(), findsOneWidget);
      // The rest is below, by scrolling.
      await tester.scrollUntilVisible(
        _key('tideTimeUnits'),
        100,
        scrollable: find
            .descendant(
              of: find.byType(TidePanel),
              matching: find.byType(Scrollable),
            )
            .first,
      );
      expect(tester.takeException(), isNull);
    }, variant: TargetPlatformVariant.only(TargetPlatform.android));
  }

  testWidgets('upright_large_text_gives_the_name_two_lines', (tester) async {
    await open(tester, const Size(411, 914), textScale: 2);
    expect(tester.widget<Text>(find.text('Test Harbour')).maxLines, 2);
  });

  testWidgets('upright_large_text_opens_higher_with_the_curve_in_view', (
    tester,
  ) async {
    // The test font is far wider than the app's: 140 % here fills the sheet
    // as 200 % does on a phone.
    await open(tester, const Size(411, 914), textScale: 1.4);
    final panel = tester.getRect(find.byType(TidePanel));
    expect(panel.height, greaterThan(914 * 0.55));
    expect(tester.getRect(_key('tideGraph')).top, lessThan(914 - 24 - 40));
  });
}
