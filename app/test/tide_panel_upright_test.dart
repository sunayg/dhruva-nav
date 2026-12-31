// SPDX-License-Identifier: GPL-3.0-or-later

// The tide station on a phone. Upright, the panel opens high enough for the
// whole curve, with the app's font, in both sizes, over gesture or button
// navigation, at 100 and 200 % text, and under the time bar. On its side
// it is wide enough for the value beside the curve.

import 'dart:io';

import 'package:dhruva/app.dart';
import 'package:dhruva/settings/ui_prefs.dart';
import 'package:dhruva/tides/tide_layer.dart';
import 'package:dhruva/tides/tide_prefs.dart';
import 'package:flutter/services.dart';
import 'package:flutter_map/flutter_map.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:latlong2/latlong.dart';
import 'package:material_ui/material_ui.dart';

import 'package:dhruva_fakes/fake_engine_api.dart';

import 'plugins/weather_support.dart' as w;
import 'tide_panel_side_test.dart' show nowDto, prediction;

/// The real font: the test one is a square per letter, twice as wide.
Future<void> loadRoboto() async {
  final root = Platform.environment['FLUTTER_ROOT'];
  if (root == null) return;
  final loader = FontLoader('Roboto');
  for (final name in ['Regular', 'Medium', 'Bold']) {
    final file = File(
      '$root/bin/cache/artifacts/material_fonts/Roboto-$name.ttf',
    );
    loader.addFont(file.readAsBytes().then((b) => ByteData.view(b.buffer)));
  }
  await loader.load();
}

Finder _key(String k) => find.byKey(Key(k));

void main() {
  late FakeEngineApi api;

  setUpAll(loadRoboto);
  setUp(() {
    api = FakeEngineApi()
      ..tidePredictionResult = prediction()
      ..tideNowResult = nowDto();
  });
  tearDown(() => api.close());

  Future<void> open(
    WidgetTester tester,
    Size size, {
    required UiSize ui,
    required double textScale,
    required double navBar,
  }) async {
    final map = MapController();
    tester.view.devicePixelRatio = 1;
    tester.view.physicalSize = size;
    final pad = FakeViewPadding(top: 48, bottom: navBar);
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

  /// Screen, size, text, system bar: the panel's top, the curve's top and
  /// foot.
  const cases = <(double, UiSize, double, double, double, double, double)>[
    (731, UiSize.comfortable, 1, 24, 255.18, 498.18, 659),
    (731, UiSize.comfortable, 1, 48, 231.18, 474.18, 635),
    (731, UiSize.comfortable, 2, 24, 44, 516, 663),
    (731, UiSize.comfortable, 2, 48, 44, 516, 639),
    (731, UiSize.compact, 1, 24, 315, 507, 667),
    (731, UiSize.compact, 1, 48, 291, 483, 643),
    (731, UiSize.compact, 2, 24, 85, 507, 667),
    (731, UiSize.compact, 2, 48, 61, 483, 643),
    (914, UiSize.comfortable, 1, 24, 397.92, 640.92, 842),
    (914, UiSize.comfortable, 1, 48, 373.92, 616.92, 818),
    (914, UiSize.comfortable, 2, 24, 172.92, 640.92, 842),
    (914, UiSize.comfortable, 2, 48, 148.92, 616.92, 818),
    (914, UiSize.compact, 1, 24, 457, 649, 809),
    (914, UiSize.compact, 1, 48, 457, 649, 809),
    (914, UiSize.compact, 2, 24, 268, 690, 850),
    (914, UiSize.compact, 2, 48, 244, 666, 826),
  ];

  for (final (h, ui, text, bar, panelTop, top, foot) in cases) {
    testWidgets('curve_in_view_${h.toInt()}_${ui.name}_${text}_$bar', (
      tester,
    ) async {
      await open(tester, Size(411, h), ui: ui, textScale: text, navBar: bar);
      final panel = tester.getRect(_key('chartPanel'));
      final curve = tester.getRect(_key('tideGraph'));
      expect(panel.top, moreOrLessEquals(panelTop, epsilon: 0.1));
      expect(curve.left, 16);
      expect(curve.right, 395);
      expect(curve.top, moreOrLessEquals(top, epsilon: 0.1));
      expect(curve.bottom, moreOrLessEquals(foot, epsilon: 0.1));
      expect(curve.height, greaterThanOrEqualTo(120));
      // Wholly on screen, above the system's bar.
      expect(curve.bottom, lessThanOrEqualTo(h - bar));
      expect(_key('mobButton').hitTestable(), findsOneWidget);
      expect(tester.takeException(), isNull);
    });
  }

  for (final ui in [UiSize.comfortable, UiSize.compact]) {
    testWidgets('curve_in_view_below_the_time_bar_${ui.name}', (tester) async {
      final now = DateTime.now().millisecondsSinceEpoch;
      api
        ..pluginNowMs = now
        ..fieldLayerList = [w.windLayer(run: now - w.hourMs)];
      await open(
        tester,
        const Size(411, 731),
        ui: ui,
        textScale: 1,
        navBar: 48,
      );
      final panel = tester.getRect(_key('chartPanel'));
      final curve = tester.getRect(_key('tideGraph'));
      final bar = tester.getRect(_key('timeBarNext'));
      expect(bar.bottom, lessThanOrEqualTo(panel.top));
      expect(curve.top, greaterThan(panel.top));
      expect(curve.bottom, lessThanOrEqualTo(731 - 48));
      expect(curve.height, greaterThanOrEqualTo(120));
      expect(tester.takeException(), isNull);
    });
  }

  for (final ui in [UiSize.comfortable, UiSize.compact]) {
    for (final size in const [Size(914, 411), Size(640, 360)]) {
      testWidgets('on_its_side_columns_${ui.name}_${size.width.toInt()}', (
        tester,
      ) async {
        await open(tester, size, ui: ui, textScale: 1, navBar: 24);
        final panel = tester.getRect(_key('chartPanel'));
        final curve = tester.getRect(_key('tideGraph'));
        expect(panel.width, 480);
        expect(panel.right, size.width);
        expect(
          curve.left,
          greaterThan(tester.getRect(_key('tideNowValue')).right),
        );
        expect(curve.height, greaterThanOrEqualTo(120));
        expect(curve.bottom, lessThanOrEqualTo(size.height - 24));
        expect(tester.takeException(), isNull);
      });
    }
  }
}
