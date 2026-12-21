// SPDX-License-Identifier: GPL-3.0-or-later

import 'dart:math' as math;

import 'package:dhruva/app.dart';
import 'package:dhruva/engine/engine_api.dart';
import 'package:dhruva/map/mark_symbols.dart';
import 'package:dhruva/map/overlays.dart';
import 'package:dhruva/mob/mob_symbol.dart';
import 'package:dhruva/theme.dart';
import 'package:flutter_map/flutter_map.dart';
import 'package:latlong2/latlong.dart';
import 'package:dhruva/settings/ui_prefs.dart';
import 'package:flutter/foundation.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';

import 'fakes/fake_engine_api.dart';
import 'fakes/fake_gpx_files.dart';

enum _Run { comfortable, compact, linux }

const _anchorage = WaypointDto(
  id: 'm1',
  name: 'Anchorage',
  pos: LatLonDto(lat: 18.92, lon: 72.83),
  sym: 'anchor',
);
const _fuel = WaypointDto(
  id: 'm2',
  name: 'Fuel dock',
  pos: LatLonDto(lat: 18.95, lon: 72.84),
);
const _mob = WaypointDto(
  id: 'm3',
  name: 'MOB 12:00',
  pos: LatLonDto(lat: 18.93, lon: 72.85),
  sym: 'mob',
);

/// An imported Garmin mark.
const _garminMob = WaypointDto(
  id: 'g1',
  name: 'Imported MOB',
  pos: LatLonDto(lat: 18.93, lon: 72.85),
  sym: 'Man Overboard',
);

MobStateDto _liveMob() => const MobStateDto(
  active: true,
  marks: [
    MobMarkDto(
      id: 'live1',
      number: 1,
      pressedAtMs: 1766000000000,
      pos: LatLonDto(lat: 18.92, lon: 72.83),
      placedByHand: false,
      movedByHand: false,
      simulated: false,
    ),
  ],
  targetId: 'live1',
  causes: [MobCauseDto(kind: MobCauseKind.press, acknowledged: false)],
  sounding: false,
  elapsedS: 5,
  tickSeq: 1,
  restored: false,
  simulatorNote: false,
);

/// A grid of [n] marks over 10..30 N, 60..80 E.
List<WaypointDto> _grid(int n) {
  final side = math.sqrt(n).ceil();
  return [
    for (var i = 0; i < n; i++)
      WaypointDto(
        id: 'k$i',
        name: 'K$i',
        pos: LatLonDto(
          lat: 10 + 20 * (i ~/ side) / side,
          lon: 60 + 20 * (i % side) / side,
        ),
      ),
  ];
}

void main() {
  test('sym_icon_table', () {
    // OpenCPN's name, and Garmin's, in any case.
    expect(markSymbolFor('anchor'), MarkSymbol.anchor);
    expect(markSymbolFor('Anchor'), MarkSymbol.anchor);
    expect(markSymbolFor('Man Overboard'), MarkSymbol.mob);
    expect(markSymbolFor('mob'), MarkSymbol.mob);
    expect(markSymbolFor('  MOB '), MarkSymbol.mob);
    // Unknown: a circle. No symbol: the plain pin marks have always had.
    expect(markSymbolFor('xyz'), MarkSymbol.circle);
    expect(markSymbolFor(''), MarkSymbol.pin);
    expect(markSymbolFor(null), MarkSymbol.pin);
  });

  late FakeEngineApi api;
  late FakeGpxFiles files;

  setUp(() {
    api = FakeEngineApi();
    files = FakeGpxFiles();
  });
  tearDown(() => api.close());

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
    tester.view.physicalSize = const Size(800, 1200);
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

  Future<void> openMarks(WidgetTester tester) async {
    await tester.tap(find.byKey(const Key('menuButton')));
    await tester.pumpAndSettle();
    await tester.tap(find.text('Marks'));
    await tester.pumpAndSettle();
  }

  for (final run in _Run.values) {
    for (final mode in [ColourModeDto.day, ColourModeDto.night]) {
      group('marks (${run.name}, ${mode.name})', () {
        final minTarget = run == _Run.comfortable ? 48.0 : 40.0;

        testWidgets('marks_page_lists_and_deletes', (tester) async {
          api.waypoints.addAll([_anchorage, _fuel]);
          await pumpApp(tester, run, mode);
          await openMarks(tester);
          expect(find.text('Anchorage'), findsOneWidget);
          expect(find.text('Fuel dock'), findsOneWidget);
          expect(find.textContaining('18°55.20′ N'), findsWidgets);
          // Cancel keeps it.
          await tester.tap(find.byKey(const Key('delete_m1')));
          await tester.pumpAndSettle();
          expect(find.byType(AlertDialog), findsOneWidget);
          await tester.tap(find.byKey(const Key('cancelButton')));
          await tester.pumpAndSettle();
          expect(api.deletedWaypoints, isEmpty);
          expect(find.text('Anchorage'), findsOneWidget);
          // Confirm deletes it, and only it.
          await tester.tap(find.byKey(const Key('delete_m1')));
          await tester.pumpAndSettle();
          await tester.tap(find.byKey(const Key('confirmDeleteButton')));
          await tester.pumpAndSettle();
          expect(api.deletedWaypoints, ['m1']);
          expect(find.text('Anchorage'), findsNothing);
          expect(find.text('Fuel dock'), findsOneWidget);
        });

        testWidgets('marks_page_empty_and_error', (tester) async {
          await pumpApp(tester, run, mode);
          await openMarks(tester);
          expect(find.text('No marks yet'), findsOneWidget);
          await tester.tap(find.byKey(const Key('backButton')));
          await tester.pumpAndSettle();
          api.failListWaypoints = const BridgeError(
            kind: BridgeErrorKind.store,
            message: 'database is locked',
          );
          await openMarks(tester);
          expect(find.textContaining('database is locked'), findsOneWidget);
        });

        testWidgets('marks_page_reloads_on_data_changed', (tester) async {
          await pumpApp(tester, run, mode);
          await openMarks(tester);
          expect(find.text('Anchorage'), findsNothing);
          api.waypoints.add(_anchorage);
          api.emit(const EngineEventDto(kind: EngineEventKind.dataChanged));
          await tester.pump(const Duration(milliseconds: 100));
          expect(find.text('Anchorage'), findsOneWidget);
        });

        testWidgets('marks_page_buttons_are_big_enough', (tester) async {
          api.waypoints.add(_anchorage);
          await pumpApp(tester, run, mode);
          await openMarks(tester);
          for (final k in ['delete_m1', 'importGpxButton', 'exportGpxButton']) {
            final size = tester.getSize(find.byKey(Key(k)));
            expect(size.height, greaterThanOrEqualTo(minTarget), reason: k);
            expect(size.width, greaterThanOrEqualTo(minTarget), reason: k);
          }
        });

        testWidgets('chart_draws_marks_by_symbol', (tester) async {
          api.waypoints.addAll([_anchorage, _fuel, _mob]);
          await pumpApp(tester, run, mode);
          Finder inMark(String id, Finder f) =>
              find.descendant(of: find.byKey(Key('mark_$id')), matching: f);
          expect(inMark('m1', find.byIcon(Icons.anchor)), findsOneWidget);
          expect(inMark('m2', find.byIcon(Icons.place)), findsOneWidget);
          // A past MOB is an ordinary mark, never the live MOB symbol.
          expect(
            inMark('m3', find.byIcon(Icons.place_outlined)),
            findsOneWidget,
          );
          expect(
            inMark(
              'm3',
              find.byWidgetPredicate(
                (w) => w is CustomPaint && w.painter is MobSymbolPainter,
              ),
            ),
            findsNothing,
          );
          // Still tappable.
          await tester.tap(find.byKey(const Key('mark_m1')));
          await tester.pumpAndSettle();
          expect(find.byKey(const Key('markRename')), findsOneWidget);
        });

        testWidgets('mark_symbols_use_the_theme_colours', (tester) async {
          api.waypoints.add(_anchorage);
          await pumpApp(tester, run, mode);
          final theme = Theme.of(
            tester.element(find.byKey(const Key('mark_m1'))),
          );
          final icon = tester.widget<Icon>(
            find.descendant(
              of: find.byKey(const Key('mark_m1')),
              matching: find.byIcon(Icons.anchor),
            ),
          );
          expect(icon.color, theme.colorScheme.primary);
        });

        testWidgets('imported_man_overboard_never_looks_like_a_live_mob', (
          tester,
        ) async {
          api.waypoints.addAll([_garminMob, _mob]);
          await pumpApp(tester, run, mode);
          final colors = Theme.of(
            tester.element(find.byKey(const Key('mark_g1'))),
          ).extension<DhruvaColors>()!;
          // The live MOB, as the engine's state draws it.
          api.emitMob(_liveMob());
          await tester.pump(const Duration(milliseconds: 100));
          await tester.tap(find.byKey(const Key('mobChartButton')));
          await tester.pump(const Duration(milliseconds: 100));
          final live = tester.widget<CustomPaint>(
            find.descendant(
              of: find.byKey(const Key('mobMark_live1')),
              matching: find.byWidgetPredicate(
                (w) => w is CustomPaint && w.painter is MobSymbolPainter,
              ),
            ),
          );
          final liveColour = (live.painter! as MobSymbolPainter).color;
          expect(liveColour, colors.mob);
          // The imported and the old engine MOB marks: another glyph,
          // another colour (in Night `primary` is the MOB red, so not it).
          for (final id in ['g1', 'm3']) {
            final mark = find.byKey(Key('mark_$id'));
            expect(
              find.descendant(
                of: mark,
                matching: find.byWidgetPredicate(
                  (w) => w is CustomPaint && w.painter is MobSymbolPainter,
                ),
              ),
              findsNothing,
              reason: '$id has no live MOB glyph',
            );
            final icon = tester.widget<Icon>(
              find.descendant(of: mark, matching: find.byType(Icon)),
            );
            expect(icon.color, isNot(liveColour), reason: id);
            expect(icon.color, isNot(colors.mob), reason: id);
          }
        });

        testWidgets('many_marks_draw_a_bounded_number_and_say_so', (
          tester,
        ) async {
          api.waypoints.addAll(_grid(100000));
          final map = MapController();
          addTearDown(map.dispose);
          await pumpApp(tester, run, mode, map: map);
          map.move(const LatLng(20, 70), 4);
          await tester.pump(const Duration(milliseconds: 100));
          final layer = find.descendant(
            of: find.byType(MarksLayer),
            matching: find.byType(MarkerLayer),
          );
          final drawn = tester.widget<MarkerLayer>(layer).markers.length;
          expect(drawn, greaterThan(0));
          expect(drawn, lessThanOrEqualTo(maxMarksDrawn));
          expect(
            find.text(
              'Showing $maxMarksDrawn of 100,000 marks here. Zoom in to see more.',
            ),
            findsOneWidget,
          );
          // Far out: no labels.
          expect(
            find.descendant(
              of: find.byType(MarkerLayer),
              matching: find.byType(Text),
            ),
            findsNothing,
          );
        });

        testWidgets('marks_off_screen_are_not_drawn_and_labels_show_close', (
          tester,
        ) async {
          api.waypoints.addAll([
            _anchorage,
            const WaypointDto(
              id: 'far',
              name: 'Far away',
              pos: LatLonDto(lat: -33.9, lon: 151.2),
            ),
          ]);
          final map = MapController();
          addTearDown(map.dispose);
          await pumpApp(tester, run, mode, map: map);
          map.move(const LatLng(18.92, 72.83), 14);
          await tester.pump(const Duration(milliseconds: 100));
          expect(find.byKey(const Key('mark_m1')), findsOneWidget);
          expect(find.byKey(const Key('mark_far')), findsNothing);
          expect(find.text('Anchorage'), findsOneWidget, reason: 'label');
          expect(find.byKey(const Key('marksHiddenNote')), findsNothing);
          // Panning to it shows it, and hides the first.
          map.move(const LatLng(-33.9, 151.2), 14);
          await tester.pump(const Duration(milliseconds: 100));
          expect(find.byKey(const Key('mark_far')), findsOneWidget);
          expect(find.byKey(const Key('mark_m1')), findsNothing);
        });

        testWidgets('marks_across_the_date_line_are_drawn_and_counted', (
          tester,
        ) async {
          api.waypoints.addAll([
            const WaypointDto(
              id: 'east',
              name: 'East side',
              pos: LatLonDto(lat: 10, lon: 179.95),
            ),
            const WaypointDto(
              id: 'west',
              name: 'West side',
              pos: LatLonDto(lat: 10, lon: -179.95),
            ),
          ]);
          final map = MapController();
          addTearDown(map.dispose);
          await pumpApp(tester, run, mode, map: map);
          map.move(const LatLng(10, 179.9), 9);
          await tester.pump(const Duration(milliseconds: 100));
          expect(find.byKey(const Key('mark_east')), findsOneWidget);
          expect(find.byKey(const Key('mark_west')), findsOneWidget);
          // Mirrored: the view just west of the line.
          map.move(const LatLng(10, -179.9), 9);
          await tester.pump(const Duration(milliseconds: 100));
          expect(find.byKey(const Key('mark_east')), findsOneWidget);
          expect(find.byKey(const Key('mark_west')), findsOneWidget);
        });

        testWidgets('past_the_cap_the_marks_nearest_the_centre_are_drawn', (
          tester,
        ) async {
          // 100k others, with the new mark last in the list and dead centre.
          api.waypoints.addAll(_grid(100000));
          api.waypoints.add(
            const WaypointDto(
              id: 'centre',
              name: 'Centre',
              pos: LatLonDto(lat: 20.0001, lon: 70.0001),
            ),
          );
          final map = MapController();
          addTearDown(map.dispose);
          await pumpApp(tester, run, mode, map: map);
          map.move(const LatLng(20, 70), 4);
          await tester.pump(const Duration(milliseconds: 100));
          expect(find.byKey(const Key('mark_centre')), findsOneWidget);
          final drawn = tester
              .widget<MarkerLayer>(
                find.descendant(
                  of: find.byType(MarksLayer),
                  matching: find.byType(MarkerLayer),
                ),
              )
              .markers;
          expect(drawn.length, lessThanOrEqualTo(maxMarksDrawn));
        });

        testWidgets('a_fix_does_not_rebuild_the_marker_list', (tester) async {
          api.waypoints.addAll(_grid(100000));
          final map = MapController();
          addTearDown(map.dispose);
          await pumpApp(tester, run, mode, map: map);
          map.move(const LatLng(20, 70), 4);
          await tester.pump(const Duration(milliseconds: 100));
          // A fix at the view's centre: the map stays where it is.
          api.emitFix(
            const PositionFixDto(
              pos: LatLonDto(lat: 20, lon: 70),
              sogKn: 5,
              accuracyM: 5,
              timeMs: 1766000000000,
              source: FixSourceDto.device,
            ),
          );
          await tester.pump(const Duration(milliseconds: 100));
          final before = MarksLayer.debugListBuilds;
          for (var i = 0; i < 3; i++) {
            api.emitFix(
              PositionFixDto(
                pos: const LatLonDto(lat: 20, lon: 70),
                sogKn: 5.0 + i,
                accuracyM: 5,
                timeMs: 1766000000000 + i,
                source: FixSourceDto.device,
              ),
            );
            await tester.pump(const Duration(milliseconds: 100));
          }
          expect(MarksLayer.debugListBuilds, before);
          // A move of the view does rebuild it.
          map.move(const LatLng(21, 71), 4);
          await tester.pump(const Duration(milliseconds: 100));
          expect(MarksLayer.debugListBuilds, greaterThan(before));
        });
      });
    }
  }
}
