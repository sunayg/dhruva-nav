// SPDX-License-Identifier: GPL-3.0-or-later

// Tapping a vector chart lists the objects under the finger: a sheet with
// the cell and one expandable row per object, in both UI sizes, as Linux
// and as Android, and in Night.

import 'dart:async';

import 'package:dhruva/app.dart';
import 'package:dhruva/engine/engine_api.dart';
import 'package:dhruva/settings/ui_prefs.dart';
import 'package:dhruva/theme.dart';
import 'package:flutter/foundation.dart';
import 'package:flutter_map/flutter_map.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';

import 'fakes/fake_engine_api.dart';

const _cell = CellSummaryDto(
  name: 'US5NY1BE',
  edition: 3,
  update: 2,
  issueDate: '20260101',
  scale: 22000,
);

const _buoy = ChartObjectDto(
  classAcronym: 'BOYLAT',
  className: 'Lateral buoy',
  name: 'Gong 4',
  prim: 'point',
  attributes: [
    ObjectAttributeDto(acronym: 'COLOUR', name: 'Colour', value: 'red'),
    ObjectAttributeDto(acronym: 'BOYSHP', name: 'Buoy shape', value: 'pillar'),
  ],
  text: 'Fl R 4s',
);

const _depth = ChartObjectDto(
  classAcronym: 'DEPARE',
  className: 'Depth area',
  prim: 'area',
  attributes: [
    ObjectAttributeDto(acronym: 'DRVAL1', name: 'Depth range 1', value: '5'),
  ],
);

ObjectsAtDto answer(
  List<ChartObjectDto> objects, {
  String? warning,
  int? scale = 22000,
}) => ObjectsAtDto(
  cell: CellSummaryDto(
    name: _cell.name,
    edition: _cell.edition,
    update: _cell.update,
    issueDate: _cell.issueDate,
    scale: scale,
    warning: warning,
  ),
  objects: objects,
);

void main() {
  late FakeEngineApi api;

  setUp(() => api = FakeEngineApi());
  tearDown(() => api.close());

  Future<void> pumpApp(
    WidgetTester tester,
    UiDensity density, {
    ColourModeDto mode = ColourModeDto.day,
    Size screen = const Size(800, 1200),
    ValueListenable<String?>? gpsOff,
  }) async {
    tester.view.physicalSize = screen;
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.reset);
    await tester.pumpWidget(
      DhruvaApp(
        api: api,
        gpsOff: gpsOff,
        initialMode: mode,
        initialSize: density == UiDensity.compact
            ? UiSize.compact
            : UiSize.comfortable,
      ),
    );
    await tester.pump(const Duration(milliseconds: 100));
  }

  Future<void> tapChart(WidgetTester tester, [Offset by = Offset.zero]) async {
    await tester.tapAt(tester.getCenter(find.byType(FlutterMap)) + by);
    await tester.pump(const Duration(milliseconds: 500));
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

      testWidgets('tap_shows_objects_sheet_$name', (tester) async {
        asLinux();
        api.objectsAtResult = answer([_buoy, _depth]);
        await pumpApp(tester, density);
        await tapChart(tester);

        expect(api.objectsAtRequests, hasLength(1));
        final (_, _, zoom, radius, pxPerMm) = api.objectsAtRequests.single;
        expect(zoom, 9.0);
        expect(radius, sizes.pickRadius);
        expect(pxPerMm, linux ? greaterThan(3) : closeTo(160 / 25.4, 1e-9));
        expect(find.text('Chart objects'), findsOneWidget);
        expect(
          find.text('US5NY1BE · edition 3 · update 2 · 1:22000'),
          findsOneWidget,
        );
        // Named object: name as title, class as subtitle. Unnamed: class.
        expect(find.text('Gong 4'), findsOneWidget);
        expect(find.text('Lateral buoy'), findsOneWidget);
        expect(find.text('Depth area'), findsOneWidget);
        expect(tester.takeException(), isNull);
      });

      testWidgets('unknown_scale_shown_as_unknown_$name', (tester) async {
        asLinux();
        api.objectsAtResult = answer([_depth], scale: null);
        await pumpApp(tester, density);
        await tapChart(tester);

        expect(
          find.text('US5NY1BE · edition 3 · update 2 · scale unknown'),
          findsOneWidget,
        );
        expect(find.textContaining('null'), findsNothing);
      });

      testWidgets('long_list_leaves_banners_in_view_$name', (tester) async {
        asLinux();
        // Tall and short (a phone on its side) screens.
        for (final screen in const [Size(800, 1200), Size(900, 480)]) {
          api.objectsAtResult = answer([
            for (var i = 0; i < 50; i++)
              ChartObjectDto(
                classAcronym: 'DEPARE',
                className: 'Depth area $i',
                prim: 'area',
                attributes: const [],
              ),
          ]);
          api.setSimulator(
            const SimConfigDto(
              start: LatLonDto(lat: 18.92, lon: 72.83),
              sogKn: 6,
              cogDeg: 250,
            ),
          );
          await pumpApp(
            tester,
            density,
            screen: screen,
            gpsOff: ValueNotifier('Location is off'),
          );
          await tapChart(tester);
          await tester.pumpAndSettle();

          final sheet = find.ancestor(
            of: find.text('Chart objects'),
            matching: find.byType(BottomSheet),
          );
          expect(sheet, findsOneWidget);
          final top = tester.getTopLeft(sheet).dy;
          final strips = [
            find.text('SIMULATOR — not real GPS'),
            find.byKey(const Key('gpsOffBanner')),
          ];
          for (final strip in strips) {
            expect(strip, findsOneWidget);
            final bottom = tester.getBottomLeft(strip).dy;
            expect(top, greaterThanOrEqualTo(bottom), reason: '$screen');
          }
          expect(
            tester.getSize(sheet).height,
            lessThanOrEqualTo(screen.height * sizes.sheetMaxScreenFraction),
            reason: '$screen',
          );
          // The list scrolls inside the sheet.
          expect(find.text('Depth area 49'), findsNothing);
          await tester.scrollUntilVisible(
            find.text('Depth area 49'),
            200,
            scrollable: find.descendant(
              of: sheet,
              matching: find.byType(Scrollable),
            ),
          );
          expect(find.text('Depth area 49'), findsOneWidget);
          expect(tester.takeException(), isNull);
          // Close the sheet for the next screen size.
          Navigator.of(tester.element(find.text('Chart objects'))).pop();
          await tester.pumpAndSettle();
        }
      });

      testWidgets('tap_while_editing_route_adds_point_not_sheet_$name', (
        tester,
      ) async {
        asLinux();
        api.objectsAtResult = answer([_buoy]);
        await pumpApp(tester, density);
        await tester.tap(find.byKey(const Key('menuButton')));
        await tester.pumpAndSettle();
        await tester.tap(find.text('New route'));
        await tester.pumpAndSettle();

        await tapChart(tester, const Offset(-100, -100));
        await tapChart(tester, const Offset(100, 100));

        expect(api.objectsAtRequests, isEmpty);
        expect(find.text('Chart objects'), findsNothing);
        await tester.tap(find.byKey(const Key('doneButton')));
        await tester.pumpAndSettle();
        expect(find.byKey(const Key('doneButton')), findsNothing);
      });

      testWidgets('no_cell_no_sheet_$name', (tester) async {
        asLinux();
        api.objectsAtResult = const ObjectsAtDto(objects: []);
        await pumpApp(tester, density);
        await tapChart(tester);

        expect(api.objectsAtRequests, hasLength(1));
        expect(find.text('Chart objects'), findsNothing);
      });

      testWidgets('objects_error_shows_nothing_$name', (tester) async {
        asLinux();
        api.onObjectsAt = (_, _) => Future.error(StateError('no engine'));
        await pumpApp(tester, density);
        await tapChart(tester);

        expect(api.objectsAtRequests, hasLength(1));
        expect(find.text('Chart objects'), findsNothing);
        expect(tester.takeException(), isNull);
      });

      testWidgets('only_latest_tap_shown_$name', (tester) async {
        asLinux();
        final first = Completer<ObjectsAtDto>();
        final second = Completer<ObjectsAtDto>();
        final pending = [first, second];
        api.onObjectsAt = (_, _) => pending.removeAt(0).future;
        await pumpApp(tester, density);
        await tapChart(tester, const Offset(-100, 0));
        await tapChart(tester, const Offset(100, 0));
        expect(api.objectsAtRequests, hasLength(2));

        // The second answer arrives first, the first one last.
        second.complete(answer([_depth]));
        await tester.pumpAndSettle();
        expect(find.text('Depth area'), findsOneWidget);
        first.complete(answer([_buoy]));
        await tester.pumpAndSettle();
        expect(find.text('Gong 4'), findsNothing);
        expect(find.text('Depth area'), findsOneWidget);
      });

      testWidgets('first_answer_late_is_dropped_$name', (tester) async {
        asLinux();
        final first = Completer<ObjectsAtDto>();
        final second = Completer<ObjectsAtDto>();
        final pending = [first, second];
        api.onObjectsAt = (_, _) => pending.removeAt(0).future;
        await pumpApp(tester, density);
        await tapChart(tester, const Offset(-100, 0));
        await tapChart(tester, const Offset(100, 0));

        // The first answer arrives while the second is still out.
        first.complete(answer([_buoy]));
        await tester.pumpAndSettle();
        expect(find.text('Chart objects'), findsNothing);
        second.complete(answer([_depth]));
        await tester.pumpAndSettle();
        expect(find.text('Depth area'), findsOneWidget);
        expect(find.text('Gong 4'), findsNothing);
      });

      testWidgets('expanding_shows_attributes_and_text_$name', (tester) async {
        asLinux();
        api.objectsAtResult = answer([_buoy]);
        await pumpApp(tester, density);
        await tapChart(tester);

        await tester.pumpAndSettle();
        expect(find.text('Colour: red'), findsNothing);
        await tester.tap(find.text('Gong 4'));
        await tester.pumpAndSettle();
        expect(find.text('Colour: red'), findsOneWidget);
        expect(find.text('Buoy shape: pillar'), findsOneWidget);
        expect(find.text('Fl R 4s'), findsOneWidget);
      });

      testWidgets('warning_shown_for_out_of_date_cell_$name', (tester) async {
        asLinux();
        api.objectsAtResult = answer([
          _depth,
        ], warning: 'US5NY1BE.002 failed: may be out of date');
        await pumpApp(tester, density);
        await tapChart(tester);

        final warning = find.text('US5NY1BE.002 failed: may be out of date');
        expect(warning, findsOneWidget);
        final text = tester.widget<Text>(warning);
        final scheme = Theme.of(tester.element(warning)).colorScheme;
        expect(text.style?.color, scheme.error);
      });

      testWidgets('rows_at_least_tap_target_$name', (tester) async {
        asLinux();
        api.objectsAtResult = answer([_buoy, _depth]);
        await pumpApp(tester, density);
        await tapChart(tester);

        await tester.pumpAndSettle();
        final min = density == UiDensity.compact ? 40.0 : 48.0;
        for (final title in ['Gong 4', 'Depth area']) {
          final row = find.ancestor(
            of: find.text(title),
            matching: find.byType(ListTile),
          );
          final h = tester.getSize(row.first).height;
          expect(h, greaterThanOrEqualTo(sizes.sheetRow), reason: title);
          expect(h, greaterThanOrEqualTo(min), reason: title);
        }
      });

      testWidgets('night_sheet_has_no_white_$name', (tester) async {
        asLinux();
        api.objectsAtResult = answer([
          _buoy,
          _depth,
        ], warning: 'US5NY1BE.002 failed: may be out of date');
        await pumpApp(tester, density, mode: ColourModeDto.night);
        await tapChart(tester);
        await tester.pumpAndSettle();
        await tester.tap(find.text('Gong 4'));
        await tester.pumpAndSettle();

        final sheet = find.ancestor(
          of: find.text('Chart objects'),
          matching: find.byType(BottomSheet),
        );
        final texts = find.descendant(
          of: sheet,
          matching: find.byType(RichText),
        );
        expect(texts, findsWidgets);
        for (final e in texts.evaluate()) {
          final c = (e.widget as RichText).text.style?.color;
          if (c == null) continue;
          final bright = [c.r, c.g, c.b].every((v) => v * 255 >= 180);
          expect(bright, isFalse, reason: '${(e.widget as RichText).text}');
        }
      });
    }
  }
}
