// SPDX-License-Identifier: GPL-3.0-or-later

import 'package:dhruva/app.dart';
import 'package:dhruva/engine/engine_api.dart';
import 'package:dhruva/map/mark_symbols.dart';
import 'package:dhruva/mob/mob_symbol.dart';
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
    ColourModeDto mode,
  ) async {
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
          expect(
            inMark(
              'm3',
              find.byWidgetPredicate(
                (w) => w is CustomPaint && w.painter is MobSymbolPainter,
              ),
            ),
            findsOneWidget,
          );
          // Still tappable.
          await tester.tap(find.byKey(const Key('mark_m1')));
          await tester.pumpAndSettle();
          expect(find.byKey(const Key('markRename')), findsOneWidget);
        });

        testWidgets('mark_symbols_use_the_theme_colours', (tester) async {
          api.waypoints.addAll([_anchorage, _mob]);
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
          final painter =
              tester
                      .widget<CustomPaint>(
                        find.descendant(
                          of: find.byKey(const Key('mark_m3')),
                          matching: find.byWidgetPredicate(
                            (w) =>
                                w is CustomPaint &&
                                w.painter is MobSymbolPainter,
                          ),
                        ),
                      )
                      .painter!
                  as MobSymbolPainter;
          expect(painter.color, theme.colorScheme.primary);
        });
      });
    }
  }
}
