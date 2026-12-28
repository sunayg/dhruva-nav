// SPDX-License-Identifier: GPL-3.0-or-later

import 'dart:math' as math;

import 'package:dhruva/app.dart';
import 'package:dhruva/engine/engine_api.dart';
import 'package:dhruva/map/mark_symbols.dart';
import 'package:dhruva/marks/marks_screen.dart';
import 'package:dhruva/map/overlays.dart';
import 'package:dhruva/layout/wide.dart';
import 'package:dhruva/mob/mob_symbol.dart';
import 'package:dhruva/theme.dart';
import 'package:flutter_map/flutter_map.dart';
import 'package:latlong2/latlong.dart';
import 'package:dhruva/settings/ui_prefs.dart';
import 'package:flutter/foundation.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';

import 'package:dhruva_fakes/fake_engine_api.dart';

import 'fakes/night_buttons.dart';
import 'fakes/test_view.dart';

import 'package:dhruva_fakes/fake_gpx_files.dart';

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
    Size size = const Size(800, 1200),
  }) async {
    if (run == _Run.linux) {
      debugDefaultTargetPlatformOverride = TargetPlatform.linux;
      addTearDown(() => debugDefaultTargetPlatformOverride = null);
    }
    tester.view.physicalSize = size;
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.reset);
    await tester.pumpWidget(
      DhruvaApp(
        initialChartView: testView,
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

  /// The view rests: past the debounce, and the reply is in.
  Future<void> settle(WidgetTester tester) async {
    // One frame, which starts the debounce, then the debounce, then the reply.
    await tester.pump();
    await tester.pump(const Duration(milliseconds: 300));
    await tester.pump(const Duration(milliseconds: 50));
  }

  Future<void> openMarks(WidgetTester tester) async {
    final menu = find.byKey(const Key('menuButton'));
    if (menu.evaluate().isNotEmpty) {
      await tester.tap(menu);
      await tester.pumpAndSettle();
      await tester.tap(find.text('Marks'));
    } else {
      await tester.tap(find.byKey(const Key('menuPlace_marks')));
    }
    await tester.pumpAndSettle();
  }

  /// Tap a row's name: opens it (or closes it).
  Future<void> tapRow(WidgetTester tester, String name) async {
    await tester.tap(find.text(name));
    await tester.pumpAndSettle();
  }

  /// Open the row, then Delete from its ⋯ menu.
  Future<void> deleteVia(WidgetTester tester, String name, String id) async {
    final delete = find.byKey(Key('delete_$id'));
    if (find.byKey(Key('rename_$id')).evaluate().isEmpty) {
      await tapRow(tester, name);
    }
    await tester.tap(
      find.descendant(
        of: find.byKey(Key('markRow_$id')),
        matching: find.byTooltip('More'),
      ),
    );
    await tester.pumpAndSettle();
    await tester.tap(delete);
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
          await deleteVia(tester, 'Anchorage', 'm1');
          expect(find.byType(AlertDialog), findsOneWidget);
          await tester.tap(find.byKey(const Key('cancelButton')));
          await tester.pumpAndSettle();
          expect(api.deletedWaypoints, isEmpty);
          expect(find.text('Anchorage'), findsOneWidget);
          // Confirm deletes it, and only it.
          await deleteVia(tester, 'Anchorage', 'm1');
          await tester.tap(find.byKey(const Key('confirmDeleteButton')));
          await tester.pumpAndSettle();
          expect(api.deletedWaypoints, ['m1']);
          expect(find.text('Anchorage'), findsNothing);
          expect(find.text('Fuel dock'), findsOneWidget);
        });

        for (final wide in [false, true]) {
          testWidgets('search_keeps_its_text_when_nothing_matches_'
              '${wide ? 'wide' : 'narrow'}', (tester) async {
            api.waypoints.addAll([_anchorage, _fuel]);
            await pumpApp(
              tester,
              run,
              mode,
              size: wide ? const Size(1280, 800) : const Size(800, 1200),
            );
            await openMarks(tester);
            final field = find.byKey(const Key('marksSearch'));
            await tester.tap(field);
            await tester.pump();
            await tester.enterText(field, 'zzz');
            await settle(tester);
            expect(find.text('No marks found'), findsOneWidget);
            expect(find.text('zzz'), findsOneWidget);
            final editable = tester.state<EditableTextState>(
              find.descendant(of: field, matching: find.byType(EditableText)),
            );
            expect(editable.widget.focusNode.hasFocus, isTrue);
            // Clear it: every mark returns, and the text stays ours.
            await tester.enterText(field, '');
            await settle(tester);
            expect(find.text('Anchorage'), findsOneWidget);
            expect(find.text('Fuel dock'), findsOneWidget);
            expect(find.text('No marks found'), findsNothing);
          });
        }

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

        for (final wide in [false, true]) {
          testWidgets(
            'marks_page_buttons_are_big_enough_${wide ? 'wide' : 'narrow'}',
            (tester) async {
              api.waypoints.add(_anchorage);
              await pumpApp(
                tester,
                run,
                mode,
                size: wide ? const Size(1280, 800) : const Size(800, 1200),
              );
              await openMarks(tester);
              await tapRow(tester, 'Anchorage');
              final keys = [
                'pageMenu',
                wide ? 'goTo_m1' : 'showOnChart_m1',
                'rename_m1',
              ];
              for (final k in keys) {
                final size = tester.getSize(find.byKey(Key(k)));
                expect(size.height, greaterThanOrEqualTo(minTarget), reason: k);
                expect(size.width, greaterThanOrEqualTo(minTarget), reason: k);
              }
              final more = tester.getSize(
                find.descendant(
                  of: find.byKey(const Key('markRow_m1')),
                  matching: find.byTooltip('More'),
                ),
              );
              expect(more.height, greaterThanOrEqualTo(minTarget));
              expect(more.width, greaterThanOrEqualTo(minTarget));
              await tester.tap(
                find.descendant(
                  of: find.byKey(const Key('markRow_m1')),
                  matching: find.byTooltip('More'),
                ),
              );
              await tester.pumpAndSettle();
              for (final k in ['delete_m1', if (!wide) 'goTo_m1']) {
                expect(
                  tester.getSize(find.byKey(Key(k))).height,
                  greaterThanOrEqualTo(minTarget),
                  reason: k,
                );
              }
              expect(tester.takeException(), isNull);
            },
          );
        }

        testWidgets('only_mob_is_filled_at_night', (tester) async {
          api.waypoints.addAll([_anchorage, _fuel]);
          await pumpApp(tester, run, mode);
          await openMarks(tester);
          await tapRow(tester, 'Anchorage');
          expectOnlyMobFilledAtNight(
            tester,
            find.byType(MarksScreen),
            night: mode == ColourModeDto.night,
          );
        });

        if (mode == ColourModeDto.night) {
          testWidgets('open_row_has_no_white_in_night', (tester) async {
            api.waypoints.addAll([_anchorage, _fuel]);
            await pumpApp(tester, run, mode);
            await openMarks(tester);
            await tapRow(tester, 'Anchorage');
            await tester.tap(
              find.descendant(
                of: find.byKey(const Key('markRow_m1')),
                matching: find.byTooltip('More'),
              ),
            );
            await tester.pumpAndSettle();
            final white = <String>[];
            void walk(Element e) {
              final w = e.widget;
              void check(Color? c, String what) {
                if (c != null &&
                    c.a > 0 &&
                    c.r > 0.5 &&
                    c.g > 0.5 &&
                    c.b > 0.5) {
                  white.add('$what $c');
                }
              }

              if (w is Material) check(w.color, 'Material');
              if (w is DecoratedBox && w.decoration is BoxDecoration) {
                check((w.decoration as BoxDecoration).color, 'Box');
              }
              if (w is RichText) check(w.text.style?.color, 'Text');
              if (w is Icon) check(w.color ?? IconTheme.of(e).color, 'Icon');
              e.visitChildren(walk);
            }

            tester.element(find.byType(MarksScreen)).visitChildren(walk);
            // The pop-up menu is in the overlay.
            final menu = find
                .ancestor(
                  of: find.byKey(const Key('delete_m1')),
                  matching: find.byType(Material),
                )
                .first;
            walk(tester.element(menu));
            expect(white, isEmpty);
          });
        }

        testWidgets('rows_closed_until_tapped', (tester) async {
          api.waypoints.addAll([_anchorage, _fuel]);
          await pumpApp(tester, run, mode);
          await openMarks(tester);
          for (final k in ['goTo', 'showOnChart', 'rename']) {
            expect(find.byKey(Key('${k}_m1')), findsNothing, reason: k);
          }
          expect(
            find.descendant(
              of: find.byKey(const Key('markRow_m1')),
              matching: find.byTooltip('More'),
            ),
            findsNothing,
          );
          await tapRow(tester, 'Anchorage');
          expect(find.byKey(const Key('showOnChart_m1')), findsOneWidget);
          expect(find.byKey(const Key('rename_m1')), findsOneWidget);
          // One open at a time.
          await tapRow(tester, 'Fuel dock');
          expect(find.byKey(const Key('rename_m1')), findsNothing);
          expect(find.byKey(const Key('rename_m2')), findsOneWidget);
          // The open one closes on a second tap.
          await tapRow(tester, 'Fuel dock');
          expect(find.byKey(const Key('rename_m2')), findsNothing);
        });

        testWidgets('wide_tap_previews_and_keeps_list', (tester) async {
          api.waypoints.addAll([_anchorage, _fuel]);
          final map = MapController();
          addTearDown(map.dispose);
          await pumpApp(
            tester,
            run,
            mode,
            map: map,
            size: const Size(1280, 800),
          );
          await openMarks(tester);
          final zoom = map.camera.zoom;
          await tapRow(tester, 'Fuel dock');
          expect(map.camera.center.latitude, closeTo(18.95, 1e-6));
          expect(map.camera.center.longitude, closeTo(72.84, 1e-6));
          expect(zoom, lessThan(12));
          expect(map.camera.zoom, 12, reason: 'a point zooms in to 12');
          // The list stays, with the row open and Go to first.
          expect(find.byKey(const Key('marksSearch')), findsOneWidget);
          expect(find.byKey(const Key('goTo_m2')), findsOneWidget);
          expect(find.byKey(const Key('showOnChart_m2')), findsNothing);
          expect(
            find.descendant(
              of: find.byKey(const Key('goTo_m2')),
              matching: find.byType(
                mode == ColourModeDto.night ? OutlinedButton : FilledButton,
              ),
            ),
            findsOneWidget,
          );
          expect(find.byKey(const Key('markRow_m1')), findsOneWidget);
        });

        testWidgets('narrow_show_on_chart_closes_page', (tester) async {
          api.waypoints.addAll([_anchorage, _fuel]);
          final map = MapController();
          addTearDown(map.dispose);
          await pumpApp(tester, run, mode, map: map);
          await openMarks(tester);
          // Narrow: a tap on a row does not move the chart.
          await tapRow(tester, 'Fuel dock');
          expect(map.camera.center.latitude, closeTo(18.92, 1e-6));
          expect(find.byKey(const Key('goTo_m2')), findsNothing);
          await tester.tap(find.byKey(const Key('showOnChart_m2')));
          await tester.pumpAndSettle();
          expect(find.byKey(const Key('marksSearch')), findsNothing);
          expect(map.camera.center.latitude, closeTo(18.95, 1e-6));
          expect(map.camera.center.longitude, closeTo(72.84, 1e-6));
        });

        for (final (from, to) in [(3.0, 12.0), (15.0, 15.0)]) {
          testWidgets('a_point_zooms_in_but_never_out_from_${from.toInt()}', (
            tester,
          ) async {
            api.waypoints.addAll([_anchorage, _fuel]);
            final map = MapController();
            addTearDown(map.dispose);
            await pumpApp(tester, run, mode, map: map);
            map.move(const LatLng(20, 70), from);
            await tester.pump();
            await openMarks(tester);
            await tapRow(tester, 'Fuel dock');
            await tester.tap(find.byKey(const Key('showOnChart_m2')));
            await tester.pumpAndSettle();
            expect(map.camera.center.latitude, closeTo(18.95, 1e-6));
            expect(map.camera.zoom, to);
          });
        }

        testWidgets('wide_window_but_page_not_in_sidebar_acts_narrow', (
          tester,
        ) async {
          // A wide window whose sidebar is too narrow: the page is a full
          // page over the chart, so it must act as a narrow one.
          api.waypoints.add(_fuel);
          final calls = <String>[];
          tester.view.physicalSize = const Size(1280, 800);
          tester.view.devicePixelRatio = 1;
          addTearDown(tester.view.reset);
          await tester.pumpWidget(
            MaterialApp(
              theme: DhruvaTheme.of(mode, density: UiDensity.comfortable),
              home: WideScope(
                child: MarksScreen(
                  api: api,
                  files: files,
                  onPreview: (_) => calls.add('preview'),
                  onShowBounds: (_) => calls.add('show'),
                  onGoTo: (_) => calls.add('goto'),
                ),
              ),
            ),
          );
          await tester.pumpAndSettle();
          await tester.tap(find.text('Fuel dock'));
          await tester.pumpAndSettle();
          expect(calls, isEmpty, reason: 'a row tap moves no hidden chart');
          expect(find.byKey(const Key('goTo_m2')), findsNothing);
          await tester.tap(find.byKey(const Key('showOnChart_m2')));
          expect(calls, ['show']);
        });

        for (final wide in [false, true]) {
          testWidgets('rename_saves_new_name_${wide ? 'wide' : 'narrow'}', (
            tester,
          ) async {
            api.waypoints.addAll([_anchorage, _fuel]);
            await pumpApp(
              tester,
              run,
              mode,
              size: wide ? const Size(1280, 800) : const Size(800, 1200),
            );
            await openMarks(tester);
            await tapRow(tester, 'Anchorage');
            await tester.tap(find.byKey(const Key('rename_m1')));
            await tester.pumpAndSettle();
            expect(find.text('Rename mark'), findsOneWidget);
            await tester.enterText(find.byKey(const Key('nameField')), 'Berth');
            await tester.tap(find.byKey(const Key('okButton')));
            await tester.pumpAndSettle();
            final saved = api.savedWaypoints.single;
            expect(saved.id, 'm1');
            expect(saved.name, 'Berth');
            expect(saved.pos, _anchorage.pos);
            expect(saved.sym, 'anchor');
            // The page's rows (the chart redraws its labels when it is shown).
            Finder onPage(String t) => find.descendant(
              of: find.byType(MarksScreen),
              matching: find.text(t),
            );
            expect(onPage('Berth'), findsOneWidget);
            expect(onPage('Anchorage'), findsNothing);
          });
        }

        testWidgets('wide_rename_and_delete_update_the_chart_at_once', (
          tester,
        ) async {
          api.waypoints.addAll([_anchorage, _fuel]);
          final map = MapController();
          addTearDown(map.dispose);
          await pumpApp(
            tester,
            run,
            mode,
            map: map,
            size: const Size(1280, 800),
          );
          await openMarks(tester);
          Finder onChart(Finder f) =>
              find.descendant(of: find.byType(MarksLayer), matching: f);
          // Rename: the chart's label changes with the page still open.
          await tapRow(tester, 'Anchorage');
          await tester.tap(find.byKey(const Key('rename_m1')));
          await tester.pumpAndSettle();
          await tester.enterText(find.byKey(const Key('nameField')), 'Berth');
          await tester.tap(find.byKey(const Key('okButton')));
          await tester.pumpAndSettle();
          expect(find.byKey(const Key('marksSearch')), findsOneWidget);
          expect(onChart(find.text('Berth')), findsOneWidget);
          expect(onChart(find.text('Anchorage')), findsNothing);
          // Delete: the mark leaves the chart.
          expect(find.byKey(const Key('mark_m1')), findsOneWidget);
          await deleteVia(tester, 'Berth', 'm1');
          await tester.tap(find.byKey(const Key('confirmDeleteButton')));
          await tester.pumpAndSettle();
          expect(find.byKey(const Key('marksSearch')), findsOneWidget);
          expect(find.byKey(const Key('mark_m1')), findsNothing);
        });

        testWidgets('delete_asks', (tester) async {
          api.waypoints.addAll([_anchorage, _fuel]);
          await pumpApp(tester, run, mode);
          await openMarks(tester);
          await deleteVia(tester, 'Anchorage', 'm1');
          expect(find.text('Delete mark?'), findsOneWidget);
          expect(api.deletedWaypoints, isEmpty);
          await tester.tap(find.byKey(const Key('cancelButton')));
          await tester.pumpAndSettle();
          expect(api.deletedWaypoints, isEmpty);
          expect(find.text('Anchorage'), findsOneWidget);
        });

        testWidgets('import_export_in_header_menu', (tester) async {
          await pumpApp(tester, run, mode);
          await openMarks(tester);
          expect(find.byKey(const Key('importGpxButton')), findsNothing);
          expect(find.byKey(const Key('exportGpxButton')), findsNothing);
          await tester.tap(find.byKey(const Key('pageMenu')));
          await tester.pumpAndSettle();
          expect(find.text('Import GPX'), findsOneWidget);
          expect(find.text('Export all'), findsOneWidget);
          await tester.tap(find.byKey(const Key('exportGpxButton')));
          await tester.pumpAndSettle();
          final (sel, path) = api.gpxExports.single;
          expect(sel.waypoints, isNull);
          expect(path, endsWith('dhruva-marks.gpx'));
          await tester.tap(find.byKey(const Key('pageMenu')));
          await tester.pumpAndSettle();
          await tester.tap(find.byKey(const Key('importGpxButton')));
          await tester.pumpAndSettle();
          expect(files.calls, contains('pick'));
        });

        for (final wide in [false, true]) {
          testWidgets(
            'go_to_${wide ? 'is_main_on_wide' : 'in_more_on_narrow'}',
            (tester) async {
              api.waypoints.addAll([_anchorage, _fuel]);
              await pumpApp(
                tester,
                run,
                mode,
                size: wide ? const Size(1280, 800) : const Size(800, 1200),
              );
              api.emitFix(
                const PositionFixDto(
                  pos: LatLonDto(lat: 18.9, lon: 72.8),
                  sogKn: 0,
                  accuracyM: 5,
                  timeMs: 1766000000000,
                  source: FixSourceDto.device,
                ),
              );
              await tester.pump(const Duration(milliseconds: 100));
              await openMarks(tester);
              await tapRow(tester, 'Fuel dock');
              if (wide) {
                await tester.tap(find.byKey(const Key('goTo_m2')));
              } else {
                expect(find.byKey(const Key('goTo_m2')), findsNothing);
                await tester.tap(
                  find.descendant(
                    of: find.byKey(const Key('markRow_m2')),
                    matching: find.byTooltip('More'),
                  ),
                );
                await tester.pumpAndSettle();
                expect(find.byKey(const Key('delete_m2')), findsOneWidget);
                await tester.tap(find.byKey(const Key('goTo_m2')));
              }
              await tester.pumpAndSettle();
              expect(api.savedRoutes.single.name, 'Go to Fuel dock');
              expect(api.activated, [api.savedRoutes.single.id]);
              // Narrow closes to the chart; wide keeps the list.
              expect(
                find.byKey(const Key('marksSearch')),
                wide ? findsOneWidget : findsNothing,
              );
            },
          );
        }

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

        testWidgets('many_marks_in_view_become_clusters_with_no_note', (
          tester,
        ) async {
          api.waypoints.addAll(_grid(100000));
          final map = MapController();
          addTearDown(map.dispose);
          await pumpApp(tester, run, mode, map: map);
          map.move(const LatLng(20, 70), 4);
          await settle(tester);
          expect(find.byType(ClusterBadge), findsWidgets);
          final layer = find.descendant(
            of: find.byType(MarksLayer),
            matching: find.byType(MarkerLayer),
          );
          // Far fewer markers than marks: the engine clustered them.
          expect(
            tester.widget<MarkerLayer>(layer).markers.length,
            lessThan(2000),
          );
          expect(find.byKey(const Key('marksHiddenNote')), findsNothing);
          expect(find.textContaining('Showing'), findsNothing);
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
          await settle(tester);
          expect(find.byKey(const Key('mark_m1')), findsOneWidget);
          expect(find.byKey(const Key('mark_far')), findsNothing);
          expect(find.text('Anchorage'), findsOneWidget, reason: 'label');
          expect(find.byKey(const Key('marksHiddenNote')), findsNothing);
          // Panning to it shows it, and hides the first.
          map.move(const LatLng(-33.9, 151.2), 14);
          await settle(tester);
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
          await settle(tester);
          expect(find.byKey(const Key('mark_east')), findsOneWidget);
          expect(find.byKey(const Key('mark_west')), findsOneWidget);
          // Mirrored: the view just west of the line.
          map.move(const LatLng(10, -179.9), 9);
          await settle(tester);
          expect(find.byKey(const Key('mark_east')), findsOneWidget);
          expect(find.byKey(const Key('mark_west')), findsOneWidget);
        });

        testWidgets('a_fix_does_not_rebuild_the_marker_list', (tester) async {
          api.waypoints.addAll(_grid(100000));
          final map = MapController();
          addTearDown(map.dispose);
          await pumpApp(tester, run, mode, map: map);
          map.move(const LatLng(20, 70), 4);
          await settle(tester);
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
          await settle(tester);
          expect(MarksLayer.debugListBuilds, greaterThan(before));
        });
      });
    }
  }
}
