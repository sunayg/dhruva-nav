// SPDX-License-Identifier: GPL-3.0-or-later

import 'dart:async';
import 'dart:io';

import 'package:dhruva/app.dart';
import 'package:dhruva/engine/engine_api.dart';
import 'package:dhruva/gpx/gpx_actions.dart';
import 'package:dhruva/map/vector/vector_layer.dart';
import 'package:dhruva/marks/marks_screen.dart';
import 'package:dhruva/settings/ui_prefs.dart';
import 'package:dhruva/theme.dart';
import 'package:flutter/foundation.dart';
import 'package:flutter/services.dart';
import 'package:flutter_map/flutter_map.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';

import 'package:dhruva_fakes/fake_engine_api.dart';
import 'package:dhruva_fakes/fake_gpx_files.dart';

/// The ways the app runs: both sizes, and Linux with Auto (Compact).
enum _Run { comfortable, compact, linux }

const _preview = GpxPreviewDto(
  fileName: 'trip.gpx',
  waypoints: [
    PreviewItemDto(index: 0, name: 'Anchorage', points: 1),
    PreviewItemDto(index: 1, name: 'Fuel dock', points: 1),
    PreviewItemDto(
      index: 2,
      name: 'Old mark',
      points: 1,
      skipReason: 'already in Dhruva',
    ),
  ],
  routes: [
    PreviewItemDto(index: 0, name: 'Harbour run', points: 5),
    PreviewItemDto(
      index: 1,
      name: 'Empty route',
      points: 0,
      skipReason: 'no valid points',
    ),
  ],
  tracks: [
    PreviewItemDto(index: 0, name: 'Day one', points: 1200),
    PreviewItemDto(
      index: 1,
      name: 'Short track',
      points: 1,
      skipReason: 'fewer than 2 points',
    ),
  ],
  problems: ['mark "Rock": no position (line 14)'],
);

const _bounds = BoundsDto(south: 36.0, west: -6.0, north: 36.2, east: -5.8);

bool _isWhite(Color c) => c.a > 0 && c.r > 0.5 && c.g > 0.5 && c.b > 0.5;

/// Every colour the widgets under [root] draw with (text, icons, boxes,
/// buttons, check boxes).
List<Color> _coloursUnder(Element root) {
  final found = <Color>[];
  void walk(Element e) {
    final w = e.widget;
    if (w is Material) found.add(w.color ?? const Color(0x00000000));
    if (w is DecoratedBox && w.decoration is BoxDecoration) {
      final d = w.decoration as BoxDecoration;
      if (d.color != null) found.add(d.color!);
    }
    if (w is RichText) {
      final c = w.text.style?.color;
      if (c != null) found.add(c);
    }
    if (w is Icon) found.add(w.color ?? IconTheme.of(e).color!);
    if (w is Checkbox) {
      final fill = w.fillColor?.resolve({WidgetState.selected});
      if (fill != null) found.add(fill);
      if (w.checkColor != null) found.add(w.checkColor!);
    }
    if (w is ButtonStyleButton) {
      final bg = w.style?.backgroundColor?.resolve({});
      final fg = w.style?.foregroundColor?.resolve({});
      if (bg != null) found.add(bg);
      if (fg != null) found.add(fg);
    }
    e.visitChildren(walk);
  }

  walk(root);
  return found;
}

void main() {
  late FakeEngineApi api;
  late FakeGpxFiles files;

  setUp(() {
    api = FakeEngineApi();
    files = FakeGpxFiles();
    api.gpxPreviewResult = _preview;
  });
  tearDown(() {
    api.close();
    // The busy flag is global: a test that ended mid-export must not leak it.
    gpxExportBusy.value = false;
  });

  Future<void> pumpApp(
    WidgetTester tester,
    _Run run,
    ColourModeDto mode, {
    MapController? map,
  }) async {
    if (run == _Run.linux) {
      debugDefaultTargetPlatformOverride = TargetPlatform.linux;
      addTearDown(() => debugDefaultTargetPlatformOverride = null);
    }
    tester.view.physicalSize = const Size(800, 2400);
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.reset);
    await tester.pumpWidget(
      DhruvaApp(
        api: api,
        gpxFiles: files,
        mapController: map,
        initialMode: mode,
        initialSize: switch (run) {
          _Run.comfortable => UiSize.comfortable,
          _Run.compact => UiSize.compact,
          _Run.linux => UiSize.auto,
        },
      ),
    );
    await tester.pump(const Duration(milliseconds: 100));
  }

  Future<void> openMenuItem(WidgetTester tester, String label) async {
    await tester.tap(find.byKey(const Key('menuButton')));
    await tester.pumpAndSettle();
    await tester.tap(find.text(label));
    await tester.pumpAndSettle();
  }

  final importButton = find.byKey(const Key('importGpxButton'));
  final exportButton = find.byKey(const Key('exportGpxButton'));

  /// Marks, Routes and Tracks have the GPX actions in the header ⋯.
  Future<void> openGpxMenu(WidgetTester tester) async {
    final menu = find.byKey(const Key('pageMenu'));
    if (menu.evaluate().isNotEmpty && importButton.evaluate().isEmpty) {
      await tester.tap(menu);
      await tester.pumpAndSettle();
    }
  }

  Future<void> tapImport(WidgetTester tester) async {
    await openGpxMenu(tester);
    await tester.tap(importButton);
  }

  Future<void> tapExport(WidgetTester tester, {bool warn = true}) async {
    await openGpxMenu(tester);
    await tester.tap(exportButton, warnIfMissed: warn);
  }

  /// Marks page, Import GPX, until the preview is up.
  Future<void> openPreview(WidgetTester tester) async {
    await openMenuItem(tester, 'Marks');
    await tapImport(tester);
    await tester.pumpAndSettle();
  }

  for (final run in _Run.values) {
    for (final mode in [ColourModeDto.day, ColourModeDto.night]) {
      group('gpx (${run.name}, ${mode.name})', () {
        Future<void> app(WidgetTester tester, {MapController? map}) =>
            pumpApp(tester, run, mode, map: map);

        final minTarget = run == _Run.comfortable ? 48.0 : 40.0;

        testWidgets('import_button_on_marks_routes_tracks_pages', (
          tester,
        ) async {
          await app(tester);
          for (final (label, page) in [
            ('Marks', 'Marks'),
            ('Routes', 'Routes'),
            ('Tracks', 'Tracks'),
          ]) {
            await openMenuItem(tester, label);
            expect(find.text(page), findsWidgets);
            await openGpxMenu(tester);
            expect(importButton, findsOneWidget, reason: label);
            expect(
              tester.getSize(importButton).height,
              greaterThanOrEqualTo(minTarget),
              reason: label,
            );
            expect(exportButton, findsOneWidget, reason: label);
            await tester.tapAt(const Offset(2, 2));
            await tester.pumpAndSettle();
            await tester.tap(find.byKey(const Key('backButton')));
            await tester.pumpAndSettle();
          }
        });

        testWidgets('import_button_picks_a_file_and_reads_its_preview', (
          tester,
        ) async {
          await app(tester);
          await openPreview(tester);
          expect(files.calls.first, 'pick');
          expect(api.gpxPreviewPaths, ['/cache/gpx-import/u1/trip.gpx']);
        });

        testWidgets('cancelled_picker_does_nothing', (tester) async {
          files.picked = null;
          await app(tester);
          await openPreview(tester);
          expect(api.gpxPreviewPaths, isEmpty);
          expect(find.byKey(const Key('gpxImportSheet')), findsNothing);
        });

        testWidgets('no_picker_is_told_on_the_page', (tester) async {
          files.pickError = StateError('no portal');
          await app(tester);
          await openPreview(tester);
          expect(find.byKey(const Key('gpxImportSheet')), findsNothing);
          expect(
            find.textContaining('Could not open the file'),
            findsOneWidget,
          );
        });

        testWidgets('a_too_big_file_names_itself_once', (tester) async {
          files.pickError = const GpxTooBig('huge.gpx');
          await app(tester);
          await openPreview(tester);
          expect(
            find.text('Could not open huge.gpx: larger than 1 GiB'),
            findsOneWidget,
          );
        });

        testWidgets('preview_lists_counts_names_and_problems_with_file_name', (
          tester,
        ) async {
          await app(tester);
          await openPreview(tester);
          expect(find.byKey(const Key('gpxImportSheet')), findsOneWidget);
          expect(find.text('trip.gpx'), findsOneWidget);
          expect(
            find.text('3 marks, 2 routes, 2 tracks in this file'),
            findsOneWidget,
          );
          for (final n in [
            'Anchorage',
            'Fuel dock',
            'Harbour run',
            'Day one',
          ]) {
            expect(find.text(n), findsOneWidget, reason: n);
          }
          expect(find.text('5 points'), findsOneWidget);
          expect(find.text('1,200 points'), findsOneWidget);
          expect(find.text('Problems in trip.gpx'), findsOneWidget);
          expect(
            find.text('mark "Rock": no position (line 14)'),
            findsOneWidget,
          );
          expect(
            tester.getSize(find.byKey(const Key('item_waypoint_0'))).height,
            greaterThanOrEqualTo(minTarget),
          );
        });

        // The words of two rows are about as far apart whether the names
        // take one line or several.
        testWidgets('rows_are_evenly_spaced_whatever_the_names', (
          tester,
        ) async {
          final long = List.filled(12, 'long name').join(' ');
          PreviewItemDto mark(int i, String name) =>
              PreviewItemDto(index: i, name: name, points: 1);
          api.gpxPreviewResult = GpxPreviewDto(
            fileName: 'trip.gpx',
            waypoints: [
              mark(0, 'A'),
              mark(1, 'B'),
              mark(2, '$long one'),
              mark(3, '$long two'),
            ],
            routes: const [],
            tracks: const [],
            problems: const [],
          );
          await app(tester);
          await openPreview(tester);
          double between(String a, String b) =>
              tester.getRect(find.text(b)).top -
              tester.getRect(find.text(a)).bottom;
          final short = between('A', 'B');
          final tall = between('$long one', '$long two');
          expect(
            tester.getSize(find.text('$long one')).height,
            greaterThan(tester.getSize(find.text('A')).height),
            reason: 'the long name takes more than one line',
          );
          expect((short - tall).abs(), lessThanOrEqualTo(4));
        });

        testWidgets('duplicates_greyed_with_reason_and_unchecked', (
          tester,
        ) async {
          await app(tester);
          await openPreview(tester);
          Checkbox box(String k) =>
              tester.widget<Checkbox>(find.byKey(Key('check_$k')));
          // Fine items are checked and can be changed.
          expect(box('waypoint_0').value, isTrue);
          expect(box('waypoint_0').onChanged, isNotNull);
          // Skipped ones are unchecked, cannot be checked, and say why.
          for (final k in ['waypoint_2', 'route_1', 'track_1']) {
            expect(box(k).value, isFalse, reason: k);
            expect(box(k).onChanged, isNull, reason: k);
          }
          expect(find.text('already in Dhruva'), findsOneWidget);
          expect(find.text('no valid points'), findsOneWidget);
          expect(find.text('fewer than 2 points'), findsOneWidget);
          // Greyed: the name is drawn fainter than a fine item's.
          Color? nameColour(String name) =>
              tester.widget<Text>(find.text(name)).style?.color;
          expect(nameColour('Old mark'), isNotNull);
          expect(nameColour('Old mark'), isNot(nameColour('Anchorage')));
          // Tapping a greyed row changes nothing.
          await tester.tap(find.byKey(const Key('item_waypoint_2')));
          await tester.pump();
          expect(box('waypoint_2').value, isFalse);
        });

        testWidgets('import_sends_only_checked_items', (tester) async {
          await app(tester);
          await openPreview(tester);
          await tester.tap(find.byKey(const Key('item_waypoint_1')));
          await tester.pump();
          await tester.tap(find.byKey(const Key('item_track_0')));
          await tester.pump();
          await tester.tap(find.byKey(const Key('importButton')));
          await tester.pumpAndSettle();
          final (path, sel) = api.gpxImports.single;
          expect(path, '/cache/gpx-import/u1/trip.gpx');
          expect(sel.waypoints, [0]);
          expect(sel.routes, [0]);
          expect(sel.tracks, isEmpty);
        });

        testWidgets('import_with_nothing_checked_is_off', (tester) async {
          await app(tester);
          await openPreview(tester);
          for (final k in ['waypoint_0', 'waypoint_1', 'route_0', 'track_0']) {
            await tester.tap(find.byKey(Key('item_$k')));
            await tester.pump();
          }
          final b = tester.widget<FilledButton>(
            find.byKey(const Key('importButton')),
          );
          expect(b.onPressed, isNull);
        });

        testWidgets('summary_text', (tester) async {
          api.gpxImportResult = const GpxImportReportDto(
            waypoints: 12,
            routes: 2,
            tracks: 1,
            skippedCount: 3,
            skipped: [
              'mark "A": already in Dhruva',
              'mark "B": already in Dhruva',
              // The count comes from the engine, not from this text.
              '9 more not listed',
            ],
            bounds: _bounds,
          );
          await app(tester);
          await openPreview(tester);
          await tester.tap(find.byKey(const Key('importButton')));
          await tester.pumpAndSettle();
          expect(
            find.text('12 marks, 2 routes, 1 track imported; 3 skipped — show'),
            findsOneWidget,
          );
          // The skipped lines come up on a tap.
          expect(find.text('mark "A": already in Dhruva'), findsNothing);
          await tester.tap(find.byKey(const Key('importSummary')));
          await tester.pumpAndSettle();
          expect(find.text('mark "A": already in Dhruva'), findsOneWidget);
          expect(find.text('9 more not listed'), findsOneWidget);
          expect(
            tester.getSize(find.byKey(const Key('importSummary'))).height,
            greaterThanOrEqualTo(minTarget),
          );
          // The cache copy is gone once the import is over.
          expect(files.deleted, isEmpty);
          await tester.tap(find.byKey(const Key('importDoneButton')));
          await tester.pumpAndSettle();
          expect(files.deleted, ['/cache/gpx-import/u1/trip.gpx']);
        });

        testWidgets('summary_without_skips_and_truncated_file', (tester) async {
          api.gpxImportResult = const GpxImportReportDto(
            waypoints: 1,
            routes: 0,
            tracks: 0,
            skippedCount: 0,
            skipped: [],
            truncated: 'trip.gpx ends early: 4 items were read',
          );
          await app(tester);
          await openPreview(tester);
          await tester.tap(find.byKey(const Key('importButton')));
          await tester.pumpAndSettle();
          expect(find.text('1 mark imported'), findsOneWidget);
          expect(
            find.text('trip.gpx ends early: 4 items were read'),
            findsOneWidget,
          );
          // Nothing to show on the chart without bounds.
          expect(find.byKey(const Key('showOnChartButton')), findsNothing);
        });

        testWidgets('import_error_is_told_and_the_copy_deleted', (
          tester,
        ) async {
          api.gpxImportError = const BridgeError(
            kind: BridgeErrorKind.store,
            message: 'disk full',
          );
          await app(tester);
          await openPreview(tester);
          await tester.tap(find.byKey(const Key('importButton')));
          await tester.pumpAndSettle();
          expect(
            find.text('trip.gpx: import failed: disk full'),
            findsOneWidget,
          );
          await tester.tap(find.byKey(const Key('cancelImportButton')));
          await tester.pumpAndSettle();
          expect(files.deleted, ['/cache/gpx-import/u1/trip.gpx']);
        });

        testWidgets('sheet_cannot_be_dismissed_while_importing', (
          tester,
        ) async {
          api.gpxImportGate = Completer<void>();
          api.gpxImportResult = const GpxImportReportDto(
            waypoints: 1,
            routes: 0,
            tracks: 0,
            skippedCount: 0,
            skipped: [],
          );
          await app(tester);
          await openPreview(tester);
          await tester.tap(find.byKey(const Key('importButton')));
          await tester.pump(const Duration(milliseconds: 100));
          expect(find.byKey(const Key('importProgress')), findsOneWidget);
          final sheet = find.byKey(const Key('gpxImportSheet'));
          // Barrier tap, drag down and the back button all do nothing.
          await tester.tapAt(const Offset(10, 10));
          await tester.pump(const Duration(milliseconds: 400));
          expect(sheet, findsOneWidget, reason: 'barrier');
          await tester.drag(sheet, const Offset(0, 600));
          await tester.pump(const Duration(milliseconds: 400));
          expect(sheet, findsOneWidget, reason: 'drag');
          await tester.binding.handlePopRoute();
          await tester.pump(const Duration(milliseconds: 400));
          expect(sheet, findsOneWidget, reason: 'back');
          // The engine still reads the copy: it must not be deleted.
          expect(files.deleted, isEmpty);
          api.gpxImportGate!.complete();
          await tester.pumpAndSettle();
          expect(sheet, findsOneWidget, reason: 'the summary is up');
          await tester.tap(find.byKey(const Key('importDoneButton')));
          await tester.pumpAndSettle();
          expect(sheet, findsNothing);
          expect(files.deleted, ['/cache/gpx-import/u1/trip.gpx']);
        });

        testWidgets('the_users_own_file_is_used_in_place_and_never_deleted', (
          tester,
        ) async {
          // Linux: the picker's path goes to the engine as it is.
          files.picked = '/home/me/Documents/trip.gpx';
          files.pickedIsCopy = false;
          await app(tester);
          await openPreview(tester);
          expect(api.gpxPreviewPaths, ['/home/me/Documents/trip.gpx']);
          await tester.tap(find.byKey(const Key('importButton')));
          await tester.pumpAndSettle();
          expect(api.gpxImports.single.$1, '/home/me/Documents/trip.gpx');
          await tester.tap(find.byKey(const Key('importDoneButton')));
          await tester.pumpAndSettle();
          expect(files.deleted, isEmpty);
          // Nor on cancel, nor after a bad file.
          await tapImport(tester);
          await tester.pumpAndSettle();
          await tester.tap(find.byKey(const Key('cancelImportButton')));
          await tester.pumpAndSettle();
          expect(files.deleted, isEmpty);
          api.gpxPreviewError = const BridgeError(
            kind: BridgeErrorKind.badFile,
            message: 'trip.gpx: not a GPX file',
          );
          await tapImport(tester);
          await tester.pumpAndSettle();
          await tester.tap(find.byKey(const Key('cancelImportButton')));
          await tester.pumpAndSettle();
          expect(files.deleted, isEmpty);
        });

        testWidgets('preview_error_names_the_file_unless_the_engine_did', (
          tester,
        ) async {
          api.gpxPreviewError = const BridgeError(
            kind: BridgeErrorKind.store,
            message: 'database is locked',
          );
          await app(tester);
          await openPreview(tester);
          expect(find.text('trip.gpx: database is locked'), findsOneWidget);
        });

        testWidgets('show_on_chart_fits_bounds', (tester) async {
          api.gpxImportResult = const GpxImportReportDto(
            waypoints: 2,
            routes: 0,
            tracks: 0,
            skippedCount: 0,
            skipped: [],
            bounds: _bounds,
          );
          await app(tester);
          await openPreview(tester);
          await tester.tap(find.byKey(const Key('importButton')));
          await tester.pumpAndSettle();
          await tester.tap(find.byKey(const Key('showOnChartButton')));
          await tester.pumpAndSettle();
          // Back on the chart, the imported box in view.
          expect(find.byType(MarksScreen), findsNothing);
          final camera = MapCamera.of(
            tester.element(find.byType(TileLayer).first),
          );
          final seen = camera.visibleBounds;
          expect(seen.south, lessThanOrEqualTo(_bounds.south));
          expect(seen.north, greaterThanOrEqualTo(_bounds.north));
          expect(seen.west, lessThanOrEqualTo(_bounds.west));
          expect(seen.east, greaterThanOrEqualTo(_bounds.east));
          // Not zoomed out to the world: the box fills a good part.
          expect(camera.zoom, greaterThan(8));
        });

        testWidgets('show_on_chart_for_a_single_point', (tester) async {
          api.gpxImportResult = const GpxImportReportDto(
            waypoints: 1,
            routes: 0,
            tracks: 0,
            skippedCount: 0,
            skipped: [],
            bounds: BoundsDto(south: 36, west: -6, north: 36, east: -6),
          );
          await app(tester);
          await openPreview(tester);
          await tester.tap(find.byKey(const Key('importButton')));
          await tester.pumpAndSettle();
          await tester.tap(find.byKey(const Key('showOnChartButton')));
          await tester.pumpAndSettle();
          final camera = MapCamera.of(
            tester.element(find.byType(TileLayer).first),
          );
          expect(camera.center.latitude, closeTo(36, 0.01));
          expect(camera.center.longitude, closeTo(-6, 0.01));
          expect(camera.zoom, lessThanOrEqualTo(18));
        });

        testWidgets('show_on_chart_across_the_date_line', (tester) async {
          api.gpxImportResult = const GpxImportReportDto(
            waypoints: 2,
            routes: 0,
            tracks: 0,
            skippedCount: 0,
            skipped: [],
            bounds: BoundsDto(
              south: -17,
              west: 179.8,
              north: -16.8,
              east: -179.8,
            ),
          );
          await app(tester);
          await openPreview(tester);
          await tester.tap(find.byKey(const Key('importButton')));
          await tester.pumpAndSettle();
          await tester.tap(find.byKey(const Key('showOnChartButton')));
          await tester.pumpAndSettle();
          final camera = MapCamera.of(
            tester.element(find.byType(TileLayer).first),
          );
          expect(camera.center.latitude, closeTo(-16.9, 0.05));
          // The centre is on the date line, not on the far side of the
          // world, and the view is close, not the whole globe.
          expect(camera.center.longitude.abs(), greaterThan(179.5));
          expect(camera.zoom, greaterThan(8));
        });

        testWidgets('bad_file_message_names_file', (tester) async {
          api.gpxPreviewError = const BridgeError(
            kind: BridgeErrorKind.badFile,
            message: 'trip.gpx: this is not a GPX file',
          );
          await app(tester);
          await openPreview(tester);
          expect(find.text('trip.gpx: this is not a GPX file'), findsOneWidget);
          expect(find.byKey(const Key('importButton')), findsNothing);
          await tester.tap(find.byKey(const Key('cancelImportButton')));
          await tester.pumpAndSettle();
          expect(files.deleted, ['/cache/gpx-import/u1/trip.gpx']);
          expect(api.gpxImports, isEmpty);
        });

        testWidgets('cancel_deletes_cache_copy', (tester) async {
          await app(tester);
          await openPreview(tester);
          expect(files.deleted, isEmpty);
          await tester.tap(find.byKey(const Key('cancelImportButton')));
          await tester.pumpAndSettle();
          expect(files.deleted, ['/cache/gpx-import/u1/trip.gpx']);
          expect(api.gpxImports, isEmpty);
          expect(find.byKey(const Key('gpxImportSheet')), findsNothing);
        });

        testWidgets('export_warns_over_2m_points', (tester) async {
          api.gpxPointCount = 2000001;
          await app(tester);
          await openMenuItem(tester, 'Tracks');
          await tapExport(tester);
          await tester.pumpAndSettle();
          expect(find.byType(AlertDialog), findsOneWidget);
          expect(
            find.text(
              '2,000,001 track points. Dhruva can open only 2,000,000 from one '
              'file. Export each track on its own instead.',
            ),
            findsOneWidget,
          );
          expect(api.gpxExports, isEmpty);
          await tester.tap(find.byKey(const Key('cancelButton')));
          await tester.pumpAndSettle();
          expect(api.gpxExports, isEmpty);
          // "Export anyway" goes on.
          await tapExport(tester);
          await tester.pumpAndSettle();
          await tester.tap(find.byKey(const Key('exportAnywayButton')));
          await tester.pumpAndSettle();
          expect(api.gpxExports, hasLength(1));
        });

        testWidgets('export_all_tracks_saves_through_the_picker', (
          tester,
        ) async {
          api.gpxPointCount = 2000000;
          await app(tester);
          await openMenuItem(tester, 'Tracks');
          await tapExport(tester);
          await tester.pumpAndSettle();
          expect(find.byType(AlertDialog), findsNothing);
          final (sel, path) = api.gpxExports.single;
          expect(path, '/cache/gpx-export/e1/dhruva-tracks.gpx');
          expect(sel.tracks, isNull); // all tracks
          expect(sel.waypoints, isEmpty);
          expect(sel.routes, isEmpty);
          expect(files.saved, [
            ('/cache/gpx-export/e1/dhruva-tracks.gpx', 'dhruva-tracks.gpx'),
          ]);
          // The temp file goes either way.
          expect(files.deleted, ['/cache/gpx-export/e1/dhruva-tracks.gpx']);
        });

        testWidgets('export_one_track_by_its_own_button', (tester) async {
          api.tracks['t1'] = const TrackDto(
            id: 't1',
            name: 'Day one',
            points: [],
          );
          await app(tester);
          await openMenuItem(tester, 'Tracks');
          await tester.tap(find.byKey(const Key('trackRow_t1')));
          await tester.pumpAndSettle();
          await tester.tap(find.byKey(const Key('export_t1')));
          await tester.pumpAndSettle();
          final (sel, path) = api.gpxExports.single;
          expect(sel.tracks, ['t1']);
          expect(sel.routes, isEmpty);
          expect(sel.waypoints, isEmpty);
          expect(path, '/cache/gpx-export/e1/dhruva-day-one.gpx');
        });

        testWidgets('a_second_export_tap_while_one_runs_does_nothing', (
          tester,
        ) async {
          api.gpxExportGate = Completer<void>();
          await app(tester);
          await openMenuItem(tester, 'Marks');
          await tapExport(tester);
          // The menu closes, then the export starts.
          await tester.pumpAndSettle();
          await tapExport(tester, warn: false);
          await tester.pump(const Duration(milliseconds: 100));
          expect(api.gpxExports, hasLength(1));
          expect(files.calls.where((c) => c == 'exportPath'), hasLength(1));
          await openGpxMenu(tester);
          expect(
            tester.widget<PopupMenuItem<String>>(exportButton).enabled,
            isFalse,
            reason: 'the item is off while an export runs',
          );
          await tester.tapAt(const Offset(2, 2));
          await tester.pumpAndSettle();
          api.gpxExportGate!.complete();
          await tester.pumpAndSettle();
          expect(files.saved, hasLength(1));
          // Done: Export works again, with a new temp path.
          await tapExport(tester);
          await tester.pumpAndSettle();
          expect(api.gpxExports, hasLength(2));
          expect(api.gpxExports[0].$2, isNot(api.gpxExports[1].$2));
        });

        testWidgets('export_says_what_was_left_out', (tester) async {
          api.gpxExportSkipped = 2;
          await app(tester);
          await openMenuItem(tester, 'Marks');
          await tapExport(tester);
          await tester.pumpAndSettle();
          expect(
            find.textContaining('2 positions could not be written'),
            findsOneWidget,
          );
          final (sel, _) = api.gpxExports.single;
          expect(sel.waypoints, isNull);
          expect(sel.routes, isEmpty);
          expect(sel.tracks, isEmpty);
        });

        testWidgets('export_cancelled_in_the_save_dialog_says_nothing', (
          tester,
        ) async {
          files.saves = false;
          await app(tester);
          await openMenuItem(tester, 'Marks');
          await tapExport(tester);
          await tester.pumpAndSettle();
          expect(find.byType(SnackBar), findsNothing);
          expect(files.deleted, ['/cache/gpx-export/e1/dhruva-marks.gpx']);
        });

        testWidgets('export_error_is_told', (tester) async {
          api.gpxExportError = const BridgeError(
            kind: BridgeErrorKind.store,
            message: 'disk full',
          );
          await app(tester);
          await openMenuItem(tester, 'Marks');
          await tapExport(tester);
          await tester.pumpAndSettle();
          expect(find.textContaining('disk full'), findsOneWidget);
          expect(files.saved, isEmpty);
          expect(files.deleted, ['/cache/gpx-export/e1/dhruva-marks.gpx']);
        });

        testWidgets('night_preview_no_white_and_warning_colour', (
          tester,
        ) async {
          await app(tester);
          await openPreview(tester);
          final sheet = find.byKey(const Key('gpxImportSheet'));
          final context = tester.element(sheet);
          final warning = Theme.of(context).extension<DhruvaColors>()!.warning;
          // Problems are drawn in the mode's warning colour.
          final problem = tester.widget<Text>(
            find.text('mark "Rock": no position (line 14)'),
          );
          expect(problem.style?.color, warning);
          if (mode == ColourModeDto.night) {
            for (final c in _coloursUnder(context)) {
              expect(_isWhite(c), isFalse, reason: '$c is white in Night');
            }
            final scaffold = _coloursUnder(
              tester.element(find.byKey(const Key('importButton'))),
            );
            expect(scaffold.any(_isWhite), isFalse);
          }
        });

        testWidgets('data_changed_reloads_marks_but_not_the_charts', (
          tester,
        ) async {
          await app(tester);
          int generation() => tester
              .widget<VectorChartLayer>(find.byType(VectorChartLayer))
              .generation;
          final g = generation();
          final tiles = api.tileRequests.length;
          api.waypoints.add(
            const WaypointDto(
              id: 'new1',
              name: 'Imported',
              pos: LatLonDto(lat: 18.92, lon: 72.83),
            ),
          );
          expect(find.byKey(const Key('mark_new1')), findsNothing);
          api.emit(const EngineEventDto(kind: EngineEventKind.dataChanged));
          await tester.pump(const Duration(milliseconds: 100));
          await tester.pump(); // the reply
          expect(find.byKey(const Key('mark_new1')), findsOneWidget);
          expect(generation(), g, reason: 'the charts are not redrawn');
          expect(api.tileRequests.length, tiles);
          // A real chart change still redraws.
          api.emit(const EngineEventDto(kind: EngineEventKind.chartsChanged));
          await tester.pump(const Duration(milliseconds: 100));
          expect(generation(), g + 1);
        });

        testWidgets('open_with_error_shows_a_snackbar_naming_the_file', (
          tester,
        ) async {
          final opened = StreamController<OpenedFile>();
          addTearDown(opened.close);
          tester.view.physicalSize = const Size(800, 2400);
          tester.view.devicePixelRatio = 1;
          addTearDown(tester.view.reset);
          await tester.pumpWidget(
            DhruvaApp(
              api: api,
              gpxFiles: files,
              openedGpx: opened.stream,
              initialMode: mode,
              initialSize: run == _Run.comfortable
                  ? UiSize.comfortable
                  : UiSize.compact,
            ),
          );
          await tester.pump(const Duration(milliseconds: 100));
          opened.add(
            const OpenedFile.error('Could not open trip.gpx: no space'),
          );
          await tester.pump(const Duration(milliseconds: 200));
          expect(
            find.text('Could not open trip.gpx: no space'),
            findsOneWidget,
          );
          expect(api.gpxPreviewPaths, isEmpty);
        });

        testWidgets('open_with_a_file_opens_the_preview', (tester) async {
          final opened = StreamController<OpenedFile>();
          addTearDown(opened.close);
          if (run == _Run.linux) {
            debugDefaultTargetPlatformOverride = TargetPlatform.linux;
            addTearDown(() => debugDefaultTargetPlatformOverride = null);
          }
          tester.view.physicalSize = const Size(800, 2400);
          tester.view.devicePixelRatio = 1;
          addTearDown(tester.view.reset);
          await tester.pumpWidget(
            DhruvaApp(
              api: api,
              gpxFiles: files,
              openedGpx: opened.stream,
              initialMode: mode,
              initialSize: run == _Run.comfortable
                  ? UiSize.comfortable
                  : UiSize.compact,
            ),
          );
          await tester.pump(const Duration(milliseconds: 100));
          opened.add(const OpenedFile.path('/cache/gpx-import/u2/shared.gpx'));
          await tester.pumpAndSettle();
          expect(api.gpxPreviewPaths, ['/cache/gpx-import/u2/shared.gpx']);
          // No picker: the file came from outside.
          expect(files.calls, isNot(contains('pick')));
          expect(find.byKey(const Key('gpxImportSheet')), findsOneWidget);
          await tester.tap(find.byKey(const Key('cancelImportButton')));
          await tester.pumpAndSettle();
          expect(files.deleted, ['/cache/gpx-import/u2/shared.gpx']);
        });
      });
    }
  }

  group('gpx cache', () {
    late Directory cache;
    setUp(() => cache = Directory.systemTemp.createTempSync('dhruva_gpx'));
    tearDown(() => cache.deleteSync(recursive: true));

    test('cache_is_emptied_at_start', () async {
      for (final d in ['gpx-import', 'gpx-export']) {
        Directory('${cache.path}/$d').createSync();
        File('${cache.path}/$d/old.gpx').writeAsStringSync('x');
      }
      File('${cache.path}/other.txt').writeAsStringSync('keep');
      await clearGpxCache(cache);
      for (final d in ['gpx-import', 'gpx-export']) {
        final dir = Directory('${cache.path}/$d');
        expect(dir.existsSync() ? dir.listSync() : [], isEmpty, reason: d);
      }
      expect(File('${cache.path}/other.txt').existsSync(), isTrue);
    });

    test('clearing_a_missing_cache_does_not_throw', () async {
      await clearGpxCache(Directory('${cache.path}/nowhere'));
    });

    test('copy_goes_into_its_own_folder_under_a_safe_name', () async {
      final path = await copyToImportCache(
        cache,
        '../../etc/trip.gpx',
        Stream.value([60, 103, 112, 120, 62]),
      );
      final rel = path.substring(cache.path.length + 1).split('/');
      expect(rel.first, 'gpx-import');
      expect(rel.length, 3, reason: 'gpx-import/<id>/<name>');
      expect(rel.last, 'trip.gpx');
      expect(File(path).readAsStringSync(), '<gpx>');
    });

    test('two_copies_of_the_same_name_do_not_share_a_path', () async {
      final a = await copyToImportCache(cache, 'trip.gpx', Stream.value([1]));
      final b = await copyToImportCache(cache, 'trip.gpx', Stream.value([2]));
      expect(a, isNot(b));
      expect(a.split('/').last, b.split('/').last);
      expect(File(a).readAsBytesSync(), [1]);
      expect(File(b).readAsBytesSync(), [2]);
    });

    test('a_copy_stops_one_byte_past_the_limit_and_leaves_nothing', () async {
      var read = 0;
      Stream<List<int>> endless() async* {
        while (true) {
          read += 4;
          yield [1, 2, 3, 4];
        }
      }

      await expectLater(
        copyToImportCache(cache, 'big.gpx', endless(), maxBytes: 10),
        throwsA(isA<GpxTooBig>()),
      );
      // It did not read on without end: the limit plus one chunk.
      expect(read, lessThanOrEqualTo(10 + 4));
      final dir = Directory('${cache.path}/gpx-import');
      final left = dir.existsSync()
          ? dir.listSync(recursive: true).whereType<File>()
          : <File>[];
      expect(left, isEmpty, reason: 'the partial file is deleted');
    });

    test('a_copy_of_exactly_the_limit_is_kept', () async {
      final path = await copyToImportCache(
        cache,
        'ok.gpx',
        Stream.value(List.filled(10, 7)),
        maxBytes: 10,
      );
      expect(File(path).lengthSync(), 10);
    });

    test('a_failing_stream_deletes_the_partial_copy', () async {
      Stream<List<int>> broken() async* {
        yield [1, 2];
        throw const FileSystemException('read failed');
      }

      await expectLater(
        copyToImportCache(cache, 'b.gpx', broken()),
        throwsA(isA<FileSystemException>()),
      );
      final files = Directory('${cache.path}/gpx-import')
          .listSync(recursive: true)
          .whereType<File>();
      expect(files, isEmpty);
    });

    test('a_name_with_nothing_usable_gets_a_default', () {
      expect(safeGpxName(''), 'import.gpx');
      expect(safeGpxName('..'), 'import.gpx');
      expect(safeGpxName('a/b\\c.gpx'), 'c.gpx');
      expect(safeGpxName('Day 1 é.gpx'), 'Day 1 é.gpx');
      expect(safeGpxName('a\u0000b.gpx'), 'import.gpx');
      // 255 bytes is the longest name a file system takes.
      expect(safeGpxName('${'x' * 251}.gpx'), '${'x' * 251}.gpx');
      expect(safeGpxName('${'x' * 252}.gpx'), 'import.gpx');
      expect(safeGpxName('${'é' * 128}.gpx'), 'import.gpx');
    });

    group('default files', () {
      late _FakeSaveDialog dialog;
      late PickedGpx? picked;
      var opened = 0;

      DefaultGpxFiles make({required bool android}) => DefaultGpxFiles(
        cacheDir: () async => cache,
        isAndroid: android,
        picker: () async => picked,
        saveDialog: dialog,
      );

      setUp(() {
        dialog = _FakeSaveDialog();
        opened = 0;
        picked = PickedGpx(
          name: 'trip.gpx',
          path: '/home/me/Documents/trip.gpx',
          size: 5,
          open: () {
            opened++;
            return Stream.value([60, 103, 112, 120, 62]);
          },
        );
      });

      test('linux_uses_the_chosen_path_and_copies_nothing', () async {
        final pick = await make(android: false).pickForImport();
        expect(pick!.path, '/home/me/Documents/trip.gpx');
        expect(pick.isCopy, isFalse);
        expect(opened, 0, reason: 'the file is not read');
        expect(Directory('${cache.path}/gpx-import').existsSync(), isFalse);
      });

      test('android_copies_to_the_cache', () async {
        final pick = await make(android: true).pickForImport();
        expect(pick!.isCopy, isTrue);
        expect(pick.path, startsWith('${cache.path}/gpx-import/'));
        expect(pick.path, endsWith('/trip.gpx'));
        expect(File(pick.path).readAsStringSync(), '<gpx>');
      });

      test('a_cancelled_picker_gives_null', () async {
        picked = null;
        expect(await make(android: true).pickForImport(), isNull);
      });

      test('a_file_reported_over_1_gib_is_refused_unread', () async {
        picked = PickedGpx(
          name: 'huge.gpx',
          size: gpxCopyLimitBytes + 1,
          open: () {
            opened++;
            return const Stream.empty();
          },
        );
        await expectLater(
          make(android: true).pickForImport(),
          throwsA(
            isA<GpxTooBig>().having(
              (e) => e.toString(),
              'message',
              'larger than 1 GiB',
            ),
          ),
        );
        expect(opened, 0);
      });

      test('delete_only_removes_cache_copies_and_their_folder', () async {
        final own = File('${cache.path}/own.gpx')..writeAsStringSync('x');
        final pick = await make(android: true).pickForImport();
        final folder = File(pick!.path).parent;
        final f = make(android: true);
        await f.delete(own.path);
        expect(own.existsSync(), isTrue, reason: 'not a cache copy');
        await f.delete(pick.path);
        expect(File(pick.path).existsSync(), isFalse);
        expect(folder.existsSync(), isFalse);
        expect(Directory('${cache.path}/gpx-import').existsSync(), isTrue);
      });

      test('export_paths_are_unique_per_export', () async {
        final f = make(android: false);
        final a = await f.exportPath('dhruva-marks.gpx');
        final b = await f.exportPath('dhruva-marks.gpx');
        expect(a, isNot(b));
        expect(a, startsWith('${cache.path}/gpx-export/'));
        expect(a, endsWith('/dhruva-marks.gpx'));
      });

      test('linux_save_asks_for_a_path_only_and_copies_the_file', () async {
        final f = make(android: false);
        final temp = await f.exportPath('dhruva-marks.gpx');
        File(temp)
          ..createSync(recursive: true)
          ..writeAsStringSync('<gpx/>');
        final target = File('${cache.path}/chosen.gpx');
        dialog
          ..streams = false
          ..bareTarget = target.path;
        expect(await f.saveExport(temp, 'dhruva-marks.gpx'), isTrue);
        expect(dialog.bareCalls, 1);
        expect(dialog.streamCalls, 0, reason: 'nothing is read into memory');
        expect(target.readAsStringSync(), '<gpx/>');
      });

      test('linux_save_goes_through_a_part_file_and_a_rename', () async {
        final temp = await make(android: false).exportPath('dhruva-marks.gpx');
        File(temp)
          ..createSync(recursive: true)
          ..writeAsStringSync('<gpx/>');
        final target = File('${cache.path}/chosen.gpx');
        // The user's own file that happens to be named like a part file.
        final theirs = File('${target.path}.part')..writeAsStringSync('mine');
        dialog
          ..streams = false
          ..bareTarget = target.path;
        final seen = <String>[];
        final f = DefaultGpxFiles(
          cacheDir: () async => cache,
          isAndroid: false,
          saveDialog: dialog,
          copier: (from, to) async {
            seen.add(to);
            // Half the file is written, then the copy fails.
            File(to).writeAsStringSync('<gp');
            throw const FileSystemException('disk full');
          },
        );
        await expectLater(
          f.saveExport(temp, 'dhruva-marks.gpx'),
          throwsA(isA<FileSystemException>()),
        );
        // The write went to <path>.<random>.part, never to the user's own
        // <path>.part; the chosen file holds none of the half copy (the
        // dialog made it empty), and the part file is gone.
        expect(seen, hasLength(1));
        expect(
          seen.single,
          matches(
            RegExp('^${RegExp.escape(target.path)}\\.[0-9a-f]{8,}\\.part\$'),
          ),
        );
        expect(File(seen.single).existsSync(), isFalse);
        expect(theirs.readAsStringSync(), 'mine');
        expect(target.readAsStringSync(), '');
        // A copy that works is renamed over the chosen path.
        expect(await make(android: false).saveExport(temp, 'x.gpx'), isTrue);
        expect(target.readAsStringSync(), '<gpx/>');
        expect(theirs.readAsStringSync(), 'mine');
        expect(
          cache
              .listSync()
              .whereType<File>()
              .map((f) => f.path)
              .where((p) => p.endsWith('.part') && p != theirs.path),
          isEmpty,
        );
      });

      test('linux_save_cancelled_copies_nothing', () async {
        final f = make(android: false);
        final temp = await f.exportPath('dhruva-marks.gpx');
        File(temp)
          ..createSync(recursive: true)
          ..writeAsStringSync('<gpx/>');
        dialog.bareTarget = null;
        expect(await f.saveExport(temp, 'dhruva-marks.gpx'), isFalse);
      });

      test('android_save_streams_the_file', () async {
        final f = make(android: true);
        final temp = await f.exportPath('dhruva-marks.gpx');
        File(temp)
          ..createSync(recursive: true)
          ..writeAsStringSync('<gpx/>');
        dialog.streams = true;
        expect(await f.saveExport(temp, 'dhruva-marks.gpx'), isTrue);
        expect(dialog.streamCalls, 1);
        expect(dialog.bareCalls, 0);
        expect(dialog.streamed, [60, 103, 112, 120, 47, 62]);
      });
    });

    group('opened files', () {
      const channel = MethodChannel('test/open_file');

      setUp(TestWidgetsFlutterBinding.ensureInitialized);

      Future<void> ring() async {
        await TestDefaultBinaryMessengerBinding.instance.defaultBinaryMessenger
            .handlePlatformMessage(
              channel.name,
              const StandardMethodCodec().encodeMethodCall(
                const MethodCall('opened'),
              ),
              (_) {},
            );
      }

      test('a_file_opened_early_waits_for_the_cache_clean_up', () async {
        var taken = 0;
        final cleaned = Completer<void>();
        final opened = OpenedGpx(
          channel: channel,
          take: () async {
            taken++;
            return '/cache/gpx-import/u/a.gpx';
          },
        )..start(cleaned.future);
        final got = <OpenedFile>[];
        opened.files.listen(got.add);
        // The handler waits for the clean-up, so this call is still open.
        final ringing = ring();
        await pumpEventQueue();
        expect(taken, 0, reason: 'the clean-up is not done');
        cleaned.complete();
        await ringing;
        await pumpEventQueue();
        expect(taken, greaterThan(0));
        expect(got.first.path, '/cache/gpx-import/u/a.gpx');
      });

      test('a_failed_open_is_told_with_the_file_name', () async {
        final opened = OpenedGpx(
          channel: channel,
          take: () async => throw PlatformException(
            code: 'open_file',
            message: 'no space left',
            details: 'trip.gpx',
          ),
        )..start(Future.value());
        final got = await opened.files.first;
        expect(got.path, isNull);
        expect(got.error, 'Could not open trip.gpx: no space left');
      });

      test('a_failed_open_without_a_name_says_the_file', () async {
        final opened = OpenedGpx(
          channel: channel,
          take: () async =>
              throw PlatformException(code: 'open_file', message: 'bad'),
        )..start(Future.value());
        expect(
          (await opened.files.first).error,
          'Could not open the file: bad',
        );
      });
    });

    test('export_file_names_are_plain', () {
      expect(gpxExportName('Day one'), 'dhruva-day-one.gpx');
      expect(gpxExportName('  '), 'dhruva-export.gpx');
      expect(gpxExportName('A/B: c?'), 'dhruva-a-b-c.gpx');
    });

    test('thousands_are_grouped', () {
      expect(groupThousands(2000001), '2,000,001');
      expect(groupThousands(999), '999');
      expect(groupThousands(1200), '1,200');
    });
  });
}

/// A scripted save dialog: records which kind of save was asked for.
class _FakeSaveDialog implements GpxSaveDialog {
  @override
  bool streams = false;
  String? bareTarget;
  int bareCalls = 0;
  int streamCalls = 0;
  final streamed = <int>[];

  @override
  Future<Uri?> saveBare(String fileName) async {
    bareCalls++;
    final t = bareTarget;
    if (t == null) return null;
    File(t).writeAsBytesSync(const []); // as the picker does with no bytes
    return Uri.file(t);
  }

  @override
  Future<Uri?> saveStream(String fileName, Stream<Uint8List> data) async {
    streamCalls++;
    await for (final c in data) {
      streamed.addAll(c);
    }
    return Uri.parse('content://saved/$fileName');
  }
}
