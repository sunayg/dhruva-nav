// SPDX-License-Identifier: GPL-3.0-or-later

// Issue #83: a map with no chart says why. Charts drawn only closer in:
// "Zoom in to see your charts", the folder's area dashed, and "Zoom to
// <folder>". Charts switched off: "Your charts here are switched off" and
// "Switch <folder> on". "No charts" only when nothing covers the view.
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

final _off = coverageOf(ViewCoverageKind.off, offFolders: const [_sat]);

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
    api.groups.addAll([
      const ChartGroupDto(id: 'g1', name: 'West coast', elements: []),
      const ChartGroupDto(id: 'sat', name: 'Satellite', elements: []),
    ]);
    // A chart in view: with none, the sheet offers Get charts, not groups.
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

  /// Pick group `id` in the chart sheet and let the message come up.
  Future<void> switchTo(WidgetTester tester, String id) async {
    // The Charts button on a narrow window, the Charts row in the sidebar
    // on a wide one.
    await openCharts(tester);
    await tester.pumpAndSettle();
    // The groups are one tap down.
    await tester.ensureVisible(find.byKey(const Key('showingRow')));
    await tester.pumpAndSettle();
    await tester.tap(find.byKey(const Key('showingRow')));
    await tester.pumpAndSettle();
    await tester.tap(find.byKey(Key('groupChoice_$id')));
    await tester.pump();
    await tester.pump(const Duration(milliseconds: 500));
  }

  final switchOn = find.widgetWithText(TextButton, 'Switch Satellite on');
  final zoomTo = find.widgetWithText(TextButton, 'Zoom to Satellite');
  final outline = find.byKey(const Key('folderOutline'));

  testWidgets('switched_off_says_so_and_switch_on_turns_the_folder_on', (
    tester,
  ) async {
    api.coverage = _off;
    await pumpApp(tester);
    await switchTo(tester, 'sat');
    expect(api.coverageRequests, isNotEmpty);
    expect(find.text('Your charts here are switched off'), findsOneWidget);
    expect(
      find.descendant(
        of: find.byType(SnackBar),
        matching: find.textContaining('No charts'),
      ),
      findsNothing,
    );
    expect(switchOn, findsOneWidget);
    final bar = tester.widget<SnackBar>(find.byType(SnackBar));
    expect(bar.duration, greaterThanOrEqualTo(const Duration(seconds: 8)));

    await tester.tap(switchOn);
    await tester.pump();
    await tester.pump(const Duration(milliseconds: 500));
    expect(api.folderCalls, [('/c/sat', true)]);
    expect(tester.takeException(), isNull);
  });

  testWidgets('wide_message_and_action_are_clear_of_the_sidebar', (
    tester,
  ) async {
    api.coverage = _off;
    await pumpApp(tester);
    expect(find.byKey(const Key('sidebar')), findsOneWidget);
    await switchTo(tester, 'sat');
    final bar = tester.getRect(find.byKey(const Key('sidebar')));
    final message = find.text('Your charts here are switched off');
    expect(message, findsOneWidget);
    expect(tester.getRect(message).overlaps(bar), isFalse);
    expect(tester.getRect(switchOn).overlaps(bar), isFalse);
    expect(switchOn.hitTestable(), findsOneWidget);
    await tester.tap(switchOn);
    await tester.pump();
    await tester.pump(const Duration(milliseconds: 500));
    expect(api.folderCalls, [('/c/sat', true)]);
  });

  testWidgets('several_folders_off_switch_them_all_on', (tester) async {
    api.coverage = coverageOf(
      ViewCoverageKind.off,
      offFolders: const [
        _sat,
        ChartFolderDto(path: '/c/kap', name: 'kap'),
      ],
    );
    await pumpApp(tester);
    await switchTo(tester, 'sat');
    await tester.tap(find.widgetWithText(TextButton, 'Switch them on'));
    await tester.pump();
    await tester.pump(const Duration(milliseconds: 500));
    expect(api.folderCalls, [('/c/sat', true), ('/c/kap', true)]);
  });

  testWidgets('switch_on_that_fails_says_why', (tester) async {
    api.coverage = _off;
    api.failFolder = const BridgeError(
      kind: BridgeErrorKind.store,
      message: 'disk full',
    );
    await pumpApp(tester);
    await switchTo(tester, 'sat');
    await tester.tap(switchOn);
    await tester.pump();
    await tester.pump(const Duration(milliseconds: 500));
    expect(
      find.text('Could not switch the charts on: disk full'),
      findsOneWidget,
    );
  });

  testWidgets('zoomed_out_says_zoom_in_outlines_and_zooms_to_the_folder', (
    tester,
  ) async {
    api.coverage = _zoomIn;
    await pumpApp(tester);
    await switchTo(tester, 'sat');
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
    await switchTo(tester, 'sat');
    expect(outline, findsOneWidget);
    await tester.pump(const Duration(seconds: 11));
    await tester.pumpAndSettle();
    expect(find.byType(SnackBar), findsNothing);
    expect(outline, findsNothing);
  });

  testWidgets('nothing_here_keeps_no_charts_message', (tester) async {
    api.coverage = coverageOf(ViewCoverageKind.nothing);
    await pumpApp(tester);
    await switchTo(tester, 'sat');
    expect(find.text('No charts in Satellite cover this area'), findsOne);
    expect(find.byKey(const Key('messageAction')), findsNothing);
  });

  testWidgets('shown_says_nothing', (tester) async {
    api.coverage = coverageOf(ViewCoverageKind.shown);
    await pumpApp(tester);
    await switchTo(tester, 'sat');
    expect(find.byType(SnackBar), findsNothing);
  });

  testWidgets('closing_the_sheet_says_switched_off_not_nothing', (
    tester,
  ) async {
    await pumpApp(tester);
    api.coverage = coverageOf(ViewCoverageKind.nothing);
    await openCharts(tester);
    await tester.pumpAndSettle();
    // The sheet is in the sidebar on this wide window: ‹ closes it.
    await tester.tap(find.byKey(const Key('backButton')));
    await tester.pump();
    await tester.pump(const Duration(milliseconds: 500));
    expect(find.byType(SnackBar), findsNothing);

    api.coverage = _off;
    await openCharts(tester);
    await tester.pumpAndSettle();
    // The sheet is in the sidebar on this wide window: ‹ closes it.
    await tester.tap(find.byKey(const Key('backButton')));
    await tester.pump();
    await tester.pump(const Duration(milliseconds: 500));
    expect(find.text('Your charts here are switched off'), findsOneWidget);
  });

  testWidgets('bar_with_action_goes_by_itself', (tester) async {
    api.coverage = _off;
    await pumpApp(tester);
    await switchTo(tester, 'sat');
    expect(switchOn, findsOneWidget);
    await tester.pump(const Duration(seconds: 11));
    await tester.pumpAndSettle();
    expect(find.byType(SnackBar), findsNothing);
    expect(api.folderCalls, isEmpty);
  });

  testWidgets('narrow_phone_long_folder_name_fits', (tester) async {
    debugDefaultTargetPlatformOverride = TargetPlatform.android;
    try {
      api.coverage = coverageOf(
        ViewCoverageKind.off,
        offFolders: const [
          ChartFolderDto(
            path: '/c/long',
            name: 'Satellite images of the outer islands, summer survey',
          ),
        ],
      );
      await pumpApp(
        tester,
        size: UiSize.comfortable,
        view: const Size(360, 740),
      );
      await switchTo(tester, 'sat');
      final action = find.byKey(const Key('messageAction'));
      expect(action, findsOneWidget);
      expect(tester.takeException(), isNull, reason: 'no overflow');
      final target = tester.getRect(action);
      expect(target.height, greaterThanOrEqualTo(48));
      expect(target.right, lessThanOrEqualTo(360));
    } finally {
      debugDefaultTargetPlatformOverride = null;
    }
  });

  for (final size in const [UiSize.compact, UiSize.comfortable]) {
    for (final mode in const [ColourModeDto.day, ColourModeDto.night]) {
      for (final (name, coverage) in [('off', _off), ('zoom', _zoomIn)]) {
        testWidgets('message_fits_${name}_${size.name}_${mode.name}', (
          tester,
        ) async {
          // Desktop density: Linux, reset before the test's own checks end.
          debugDefaultTargetPlatformOverride = TargetPlatform.linux;
          try {
            api.coverage = coverage;
            await pumpApp(tester, size: size, mode: mode);
            await switchTo(tester, 'sat');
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
