// SPDX-License-Identifier: GPL-3.0-or-later

// Issue #83: after a group switch, a map with no chart says why. Overlay
// packs switched off get a one-tap "Show them"; charts drawn only closer
// in say to zoom in. Never a bare "No charts" for either. Both UI sizes,
// Linux density, Day and Night.

import 'package:dhruva/app.dart';
import 'package:dhruva/engine/engine_api.dart';
import 'package:dhruva/settings/ui_prefs.dart';
import 'package:dhruva/theme.dart';
import 'package:flutter/foundation.dart';
import 'package:flutter_map/flutter_map.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';

import 'fakes/fake_engine_api.dart';
import 'fakes/test_view.dart';

const _packs = ['/c/sat/a.mbtiles', '/c/sat/b.mbtiles'];

const _overlaysOff = ViewCoverageDto(
  kind: ViewCoverageKind.overlaysOff,
  zoom: 0,
  overlayPaths: _packs,
);

bool _white(Color c) => c.a > 0 && c.r > 0.5 && c.g > 0.5 && c.b > 0.5;

void main() {
  late FakeEngineApi api;

  setUp(() {
    api = FakeEngineApi();
    api.groups.addAll([
      const ChartGroupDto(id: 'g1', name: 'West coast', elements: []),
      const ChartGroupDto(id: 'sat', name: 'Satellite', elements: []),
    ]);
  });
  tearDown(() {
    debugDefaultTargetPlatformOverride = null;
    api.close();
  });

  Future<void> pumpApp(
    WidgetTester tester, {
    UiSize size = UiSize.auto,
    ColourModeDto mode = ColourModeDto.day,
  }) async {
    tester.view.physicalSize = const Size(1000, 700);
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.reset);
    await tester.pumpWidget(
      DhruvaApp(
        initialChartView: testView,
        api: api,
        initialSize: size,
        initialMode: mode,
      ),
    );
    await tester.pump(const Duration(milliseconds: 100));
  }

  /// Pick group `id` in the chart sheet and let the message come up.
  Future<void> switchTo(WidgetTester tester, String id) async {
    await tester.tap(find.byKey(const Key('groupButton')));
    await tester.pumpAndSettle();
    await tester.tap(find.byKey(Key('groupChoice_$id')));
    await tester.pump();
    await tester.pump(const Duration(milliseconds: 500));
  }

  final showThem = find.widgetWithText(SnackBarAction, 'Show them');

  testWidgets('overlays_off_says_so_and_show_them_switches_them_on', (
    tester,
  ) async {
    api.coverage = _overlaysOff;
    await pumpApp(tester);
    await switchTo(tester, 'sat');
    expect(api.coverageRequests, isNotEmpty);
    expect(
      find.text('Overlay packs in Satellite cover this area but are off'),
      findsOneWidget,
    );
    expect(find.textContaining('No charts'), findsNothing);
    expect(showThem, findsOneWidget);
    // Long enough to read and reach.
    final bar = tester.widget<SnackBar>(find.byType(SnackBar));
    expect(bar.duration, greaterThanOrEqualTo(const Duration(seconds: 8)));

    int tileLayers() => tester
        .widget<FlutterMap>(find.byType(FlutterMap))
        .children
        .whereType<TileLayer>()
        .length;
    expect(tileLayers(), 1, reason: 'no overlay layer while they are off');
    await tester.tap(showThem);
    await tester.pump();
    await tester.pump(const Duration(milliseconds: 500));
    expect(api.shownOverlays, [_packs]);
    // The overlay pack layer is back on the map.
    expect(tileLayers(), 2);
    expect(tester.takeException(), isNull);
  });

  testWidgets('show_them_bar_goes_by_itself', (tester) async {
    api.coverage = _overlaysOff;
    await pumpApp(tester);
    await switchTo(tester, 'sat');
    expect(showThem, findsOneWidget);
    // Never left over the map's bottom strips until tapped.
    await tester.pump(const Duration(seconds: 11));
    await tester.pumpAndSettle();
    expect(find.byType(SnackBar), findsNothing);
    expect(api.shownOverlays, isEmpty);
  });

  testWidgets('narrow_phone_long_group_name_fits', (tester) async {
    debugDefaultTargetPlatformOverride = TargetPlatform.android;
    try {
      api.groups.add(
        const ChartGroupDto(
          id: 'long',
          name: 'Satellite images of the outer islands, summer survey',
          elements: [],
        ),
      );
      api.coverage = _overlaysOff;
      tester.view.physicalSize = const Size(360, 740);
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
      await switchTo(tester, 'long');
      expect(showThem, findsOneWidget);
      expect(tester.takeException(), isNull, reason: 'no overflow');
      final target = tester.getRect(
        find.descendant(of: showThem, matching: find.byType(TextButton)),
      );
      expect(target.height, greaterThanOrEqualTo(48));
      expect(target.right, lessThanOrEqualTo(360));
    } finally {
      debugDefaultTargetPlatformOverride = null;
    }
  });

  testWidgets('show_them_that_fails_says_why', (tester) async {
    api.coverage = _overlaysOff;
    api.failShowOverlays = const BridgeError(
      kind: BridgeErrorKind.store,
      message: 'disk full',
    );
    await pumpApp(tester);
    await switchTo(tester, 'sat');
    await tester.tap(showThem);
    await tester.pump();
    await tester.pump(const Duration(milliseconds: 500));
    expect(find.text('Could not show the overlay packs: disk full'), findsOne);
  });

  testWidgets('zoomed_out_past_the_charts_says_zoom_in', (tester) async {
    api.coverage = const ViewCoverageDto(
      kind: ViewCoverageKind.zoomIn,
      zoom: 12,
      overlayPaths: [],
    );
    await pumpApp(tester);
    await switchTo(tester, 'sat');
    expect(
      find.text('Charts in Satellite show here when you zoom in'),
      findsOneWidget,
    );
    expect(find.textContaining('No charts'), findsNothing);
    expect(showThem, findsNothing);
  });

  testWidgets('nothing_here_keeps_no_charts_message', (tester) async {
    api.coverage = const ViewCoverageDto(
      kind: ViewCoverageKind.nothing,
      zoom: 0,
      overlayPaths: [],
    );
    await pumpApp(tester);
    await switchTo(tester, 'sat');
    expect(find.text('No charts in Satellite cover this area'), findsOne);
    expect(showThem, findsNothing);
  });

  testWidgets('shown_says_nothing', (tester) async {
    api.coverage = const ViewCoverageDto(
      kind: ViewCoverageKind.shown,
      zoom: 0,
      overlayPaths: [],
    );
    await pumpApp(tester);
    await switchTo(tester, 'sat');
    expect(find.byType(SnackBar), findsNothing);
  });

  for (final size in const [UiSize.compact, UiSize.comfortable]) {
    for (final mode in const [ColourModeDto.day, ColourModeDto.night]) {
      testWidgets('show_them_fits_${size.name}_${mode.name}', (tester) async {
        // Desktop density: Linux, reset before the test's own checks end.
        debugDefaultTargetPlatformOverride = TargetPlatform.linux;
        try {
          await _checkShowThem(tester, api, size, mode, pumpApp, switchTo);
        } finally {
          debugDefaultTargetPlatformOverride = null;
        }
      });
    }
  }
}

Future<void> _checkShowThem(
  WidgetTester tester,
  FakeEngineApi api,
  UiSize size,
  ColourModeDto mode,
  Future<void> Function(WidgetTester, {UiSize size, ColourModeDto mode})
  pumpApp,
  Future<void> Function(WidgetTester, String) switchTo,
) async {
  final showThem = find.widgetWithText(SnackBarAction, 'Show them');
  api.coverage = _overlaysOff;
  await pumpApp(tester, size: size, mode: mode);
  await switchTo(tester, 'sat');
  final sizes = DhruvaSizes.of(tester.element(showThem));
  expect(sizes.isCompact, size == UiSize.compact);
  final floor = sizes.isCompact ? 40.0 : 48.0;
  final target = tester.getRect(
    find.descendant(of: showThem, matching: find.byType(TextButton)),
  );
  expect(target.height, greaterThanOrEqualTo(floor));
  expect(target.width, greaterThanOrEqualTo(floor));
  expect(tester.takeException(), isNull, reason: 'no overflow');

  final bar = find.byType(SnackBar);
  for (final m in tester.widgetList<Material>(
    find.descendant(of: bar, matching: find.byType(Material)),
  )) {
    if (m.type == MaterialType.transparency) continue;
    final c = m.color ?? const Color(0xFF000000);
    if (mode == ColourModeDto.night) expect(_white(c), isFalse);
  }
  final texts = tester.widgetList<RichText>(
    find.descendant(of: bar, matching: find.byType(RichText)),
  );
  expect(texts, isNotEmpty);
  for (final t in texts) {
    final c = t.text.style?.color;
    expect(c, isNotNull, reason: '"${t.text.toPlainText()}"');
    if (mode == ColourModeDto.night) {
      expect(_white(c!), isFalse, reason: '"${t.text.toPlainText()}"');
    }
  }
}
