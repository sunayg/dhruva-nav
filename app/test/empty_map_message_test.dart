// SPDX-License-Identifier: GPL-3.0-or-later

// Issue #83: a map with no chart says why. Charts drawn only closer in:
// "Zoom in to see your charts", the folder's area dashed, and "Zoom".
// Charts switched off: "Your charts here are switched off" and
// "Switch on". "No charts" only when nothing covers the view.
// Both UI sizes, Linux density, Day and Night.

import 'package:dhruva/app.dart';
import 'package:dhruva/engine/engine_api.dart';
import 'package:dhruva/settings/ui_prefs.dart';
import 'package:dhruva/theme.dart';
import 'package:flutter/foundation.dart';
import 'package:flutter_map/flutter_map.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';

import 'package:dhruva_fakes/fake_engine_api.dart';

import 'fakes/test_view.dart';

const _sat = ChartFolderDto(path: '/c/sat', name: 'Satellite');

// Around the test view (18.92, 72.83), drawn from zoom 12.
final _zoomIn = coverageOf(
  ViewCoverageKind.zoomIn,
  zoom: 12,
  folder: _sat,
  south: 18.90,
  west: 72.80,
  north: 18.95,
  east: 72.86,
);

bool _white(Color c) => c.a > 0 && c.r > 0.5 && c.g > 0.5 && c.b > 0.5;

void main() {
  late FakeEngineApi api;

  setUp(() {
    api = FakeEngineApi();
    api.chartList = const [
      ChartInfoDto(
        path: '/c/sat/a.kap',
        name: 'a',
        kind: ChartKindDto.bsb,
        south: 18,
        west: 72,
        north: 20,
        east: 74,
        scale: 50000,
      ),
    ];
  });
  tearDown(() {
    debugDefaultTargetPlatformOverride = null;
    api.close();
  });

  Future<void> pumpApp(
    WidgetTester tester, {
    UiSize size = UiSize.auto,
    ColourModeDto mode = ColourModeDto.day,
    Size view = const Size(1000, 700),
  }) async {
    tester.view.physicalSize = view;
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

  /// The Charts button on a narrow window, the Charts row in the sidebar on
  /// a wide one.
  Future<void> openCharts(WidgetTester tester) async {
    final group = find.byKey(const Key('groupButton'));
    await tester.tap(
      group.evaluate().isNotEmpty
          ? group
          : find.byKey(const Key('menuPlace_charts')),
    );
  }

  /// Open "Charts on screen" and close it again: the message follows.
  Future<void> closeCharts(WidgetTester tester) async {
    await openCharts(tester);
    await tester.pumpAndSettle();
    final back = find.byKey(const Key('backButton'));
    // In the sidebar ‹ closes it; a tap outside closes the sheet.
    back.evaluate().isNotEmpty
        ? await tester.tap(back)
        : await tester.tapAt(const Offset(5, 5));
    await tester.pump();
    await tester.pump(const Duration(milliseconds: 500));
  }

  final zoomTo = find.widgetWithText(TextButton, 'Zoom');
  final outline = find.byKey(const Key('folderOutline'));

  testWidgets('zoomed_out_says_zoom_in_outlines_and_zooms_to_the_folder', (
    tester,
  ) async {
    api.coverage = _zoomIn;
    await pumpApp(tester);
    await closeCharts(tester);
    expect(find.text('Zoom in to see your charts'), findsOneWidget);
    expect(
      find.descendant(
        of: find.byType(SnackBar),
        matching: find.textContaining('No charts'),
      ),
      findsNothing,
    );
    expect(zoomTo, findsOneWidget);
    // The folder's area, dashed.
    expect(outline, findsOneWidget);
    final line = tester.widget<PolylineLayer>(outline).polylines.single;
    expect(line.pattern, isNot(const StrokePattern.solid()));
    expect(line.points.first, line.points.last);

    final map = tester.widget<FlutterMap>(find.byType(FlutterMap));
    expect(map.mapController!.camera.zoom, lessThan(12));
    await tester.tap(zoomTo);
    await tester.pump();
    await tester.pump(const Duration(milliseconds: 500));
    final after = map.mapController!.camera;
    expect(after.zoom, greaterThanOrEqualTo(12));
    expect(after.center.latitude, inInclusiveRange(18.90, 18.95));
    expect(after.center.longitude, inInclusiveRange(72.80, 72.86));
    expect(outline, findsNothing);
  });

  testWidgets('outline_goes_with_the_message', (tester) async {
    api.coverage = _zoomIn;
    await pumpApp(tester);
    await closeCharts(tester);
    expect(outline, findsOneWidget);
    await tester.pump(const Duration(seconds: 11));
    await tester.pumpAndSettle();
    expect(find.byType(SnackBar), findsNothing);
    expect(outline, findsNothing);
  });

  testWidgets('nothing_here_and_switched_off_are_left_to_the_cards', (
    tester,
  ) async {
    await pumpApp(tester);
    for (final kind in [ViewCoverageKind.nothing, ViewCoverageKind.off]) {
      api.coverage = coverageOf(kind);
      await closeCharts(tester);
      expect(find.byType(SnackBar), findsNothing);
    }
  });

  testWidgets('shown_says_nothing', (tester) async {
    api.coverage = coverageOf(ViewCoverageKind.shown);
    await pumpApp(tester);
    await closeCharts(tester);
    expect(find.byType(SnackBar), findsNothing);
  });

  for (final size in const [UiSize.compact, UiSize.comfortable]) {
    for (final mode in const [ColourModeDto.day, ColourModeDto.night]) {
      for (final (name, coverage) in [('zoom', _zoomIn)]) {
        testWidgets('message_fits_${name}_${size.name}_${mode.name}', (
          tester,
        ) async {
          // Desktop density: Linux, reset before the test's own checks end.
          debugDefaultTargetPlatformOverride = TargetPlatform.linux;
          try {
            api.coverage = coverage;
            await pumpApp(tester, size: size, mode: mode);
            await closeCharts(tester);
            _checkBar(tester, size, mode);
            if (name == 'zoom' && mode == ColourModeDto.night) {
              final line = tester
                  .widget<PolylineLayer>(find.byKey(const Key('folderOutline')))
                  .polylines
                  .single;
              expect(_white(line.color), isFalse);
            }
          } finally {
            debugDefaultTargetPlatformOverride = null;
          }
        });
      }
    }
  }
}

/// The bar's action meets the size floor, nothing overflows, and at Night
/// nothing in it is white.
void _checkBar(WidgetTester tester, UiSize size, ColourModeDto mode) {
  final action = find.byKey(const Key('messageAction'));
  expect(action, findsOneWidget);
  final sizes = DhruvaSizes.of(tester.element(action));
  expect(sizes.isCompact, size == UiSize.compact);
  final floor = sizes.isCompact ? 40.0 : 48.0;
  final target = tester.getRect(action);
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
