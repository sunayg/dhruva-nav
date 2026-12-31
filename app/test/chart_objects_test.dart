// SPDX-License-Identifier: GPL-3.0-or-later

// Tapping a vector chart says what is under the finger: a sheet with the
// object's name and, under Details, the rest and one expandable row for
// each other object, in both UI sizes, as Linux and as Android, and in
// Night.

import 'dart:async';

import 'package:dhruva/gps/gps_off.dart';
import 'package:dhruva/app.dart';
import 'package:dhruva/engine/engine_api.dart';
import 'package:dhruva/map/chart_objects_sheet.dart';
import 'package:dhruva/settings/ui_prefs.dart';
import 'package:dhruva/theme.dart';
import 'package:flutter/foundation.dart';
import 'package:flutter/gestures.dart';
import 'package:flutter_map/flutter_map.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';

import 'package:dhruva_fakes/fake_engine_api.dart';

import 'fakes/test_view.dart';
import 'helpers/menu_pages.dart';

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
  kind: 'Red buoy',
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
  main: _mainOf(objects),
  // As the engine says it: a depth area is not something drawn.
  onObject: _mainOf(objects) != null,
  depthMinM: objects.any((o) => o.classAcronym == 'DEPARE') ? 5 : null,
  depthMaxM: objects.any((o) => o.classAcronym == 'DEPARE') ? 10 : null,
);

/// As the engine picks it: none in open water.
int? _mainOf(List<ChartObjectDto> objects) {
  final i = objects.indexWhere((o) => o.classAcronym != 'DEPARE');
  return i < 0 ? null : i;
}

/// Unfolds Details, unless it is open.
Future<void> unfold(WidgetTester tester) async {
  final folded = find.descendant(
    of: find.byKey(const Key('chartDetails')),
    matching: find.byIcon(Icons.expand_more),
  );
  if (folded.evaluate().isEmpty) return;
  await tester.ensureVisible(folded.last);
  await tester.pumpAndSettle();
  await tester.tap(folded.last);
  await tester.pumpAndSettle();
}

void main() {
  late FakeEngineApi api;

  setUp(() => api = FakeEngineApi());
  tearDown(() => api.close());

  Future<void> pumpApp(
    WidgetTester tester,
    UiDensity density, {
    ColourModeDto mode = ColourModeDto.day,
    Size screen = const Size(800, 1200),
    ValueListenable<GpsOff?>? gpsOff,
  }) async {
    tester.view.physicalSize = screen;
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.reset);
    await tester.pumpWidget(
      DhruvaApp(
        initialChartView: testView,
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

  /// The sheet of a place with nothing drawn: right click, then Info.
  Future<void> info(WidgetTester tester) async {
    await tester.ensureVisible(find.byKey(const Key('placeInfo')));
    await tester.pump();
    await tester.tap(find.byKey(const Key('placeInfo')));
    await tester.pumpAndSettle();
  }

  Future<void> rightClick(
    WidgetTester tester, [
    Offset by = Offset.zero,
  ]) async {
    await tester.tapAt(
      tester.getCenter(find.byType(FlutterMap)) + by,
      buttons: kSecondaryButton,
      kind: PointerDeviceKind.mouse,
    );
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

      for (final mode in ColourModeDto.values) {
        testWidgets('the tapped spot is marked_${name}_${mode.name}', (
          tester,
        ) async {
          asLinux();
          api.objectsAtResult = answer([_buoy]);
          await pumpApp(tester, density, mode: mode);
          final marker = find.byKey(const Key('tapMarker'));
          expect(marker, findsNothing);
          final at =
              tester.getCenter(find.byType(FlutterMap)) - const Offset(60, 200);
          await tester.tapAt(at);
          await tester.pumpAndSettle();
          expect(marker, findsOneWidget);
          // High enough to stay clear of the sheet: the chart stays put.
          expect(tester.getCenter(marker).dx, closeTo(at.dx, 1));
          expect(tester.getCenter(marker).dy, closeTo(at.dy, 1));
          // The chart is not dimmed.
          for (final b in tester.widgetList<ModalBarrier>(
            find.byType(ModalBarrier),
          )) {
            expect(b.color?.a ?? 0, 0);
          }
          // One MOB, the panel's: the chart's is not there.
          expect(find.byKey(const Key('mobButton')), findsOneWidget);
          expect(
            find.descendant(
              of: find.byKey(const Key('chartPanel')),
              matching: find.byKey(const Key('mobButton')).hitTestable(),
            ),
            findsOneWidget,
          );
          // The chart is live: a tap there leaves the panel open. × closes
          // it, and the marker goes too.
          await tester.tapAt(const Offset(10, 300));
          // The map says a tap after its double tap time.
          await tester.pump(const Duration(milliseconds: 500));
          await tester.pumpAndSettle();
          expect(find.byKey(const Key('chartPanel')), findsOneWidget);
          await tester.tap(find.byKey(const Key('chartPanelClose')));
          await tester.pumpAndSettle();
          expect(find.text('Details'), findsNothing);
          expect(marker, findsNothing);
        });
      }

      testWidgets('following comes back after the sheet_$name', (tester) async {
        asLinux();
        api.objectsAtResult = answer([_buoy, _depth, _buoy, _depth]);
        await pumpApp(tester, density, screen: const Size(412, 800));
        api.emitFix(
          const PositionFixDto(
            pos: LatLonDto(lat: 18.92, lon: 72.83),
            timeMs: 0,
            source: FixSourceDto.device,
          ),
        );
        await tester.pumpAndSettle();
        expect(find.byTooltip('Centred on boat'), findsOneWidget);
        final chart = tester.getRect(find.byType(FlutterMap));
        await tester.tapAt(Offset(chart.center.dx - 40, chart.bottom - 200));
        await tester.pump(const Duration(milliseconds: 500));
        await tester.pumpAndSettle();
        await tester.tap(find.byKey(const Key('chartPanelClose')));
        await tester.pumpAndSettle();
        expect(find.byTooltip('Centred on boat'), findsOneWidget);
      });

      testWidgets('each stacked sheet keeps its own marker_$name', (
        tester,
      ) async {
        asLinux();
        api.objectsAtResult = answer([_buoy]);
        await pumpApp(tester, density, screen: const Size(1366, 768));
        final marker = find.byKey(const Key('tapMarker'));
        final first = tester.getCenter(find.byType(FlutterMap));
        Future<void> tapSpot(Offset at) async {
          await tester.tapAt(at);
          await tester.pump(const Duration(milliseconds: 500));
          await tester.pumpAndSettle();
        }

        await tapSpot(first);
        await tapSpot(first + const Offset(120, 0));
        expect(tester.getCenter(marker).dx, closeTo(first.dx + 120, 1));
        final back = find.byTooltip('Back');
        await tester.tap(back.last);
        await tester.pumpAndSettle();
        expect(find.text('Gong 4'), findsOneWidget);
        expect(tester.getCenter(marker).dx, closeTo(first.dx, 1));
        await tester.tap(back.last);
        await tester.pumpAndSettle();
        expect(marker, findsNothing);
      });

      testWidgets('a spot the sheet would cover moves up_$name', (
        tester,
      ) async {
        asLinux();
        api.objectsAtResult = answer([_buoy, _depth, _buoy, _depth]);
        await pumpApp(tester, density, screen: const Size(412, 800));
        final chart = tester.getRect(find.byType(FlutterMap));
        final at = Offset(chart.center.dx - 40, chart.bottom - 120);
        await tester.tapAt(at);
        await tester.pump(const Duration(milliseconds: 500));
        await tester.pumpAndSettle();
        final marker = tester.getRect(find.byKey(const Key('tapMarker')));
        final sheet = tester.getRect(find.byKey(const Key('chartPanel')));
        expect(marker.bottom, lessThanOrEqualTo(sheet.top));
        // Just enough.
        expect(sheet.top - marker.bottom, lessThan(sizes.gap + 2));
        expect(marker.center.dx, closeTo(at.dx, 1));
      });

      testWidgets('unfolding Details keeps the spot in view_$name', (
        tester,
      ) async {
        asLinux();
        api.objectsAtResult = answer([_buoy, _depth, _buoy, _depth]);
        await pumpApp(tester, density, screen: const Size(412, 800));
        final at = tester.getCenter(find.byType(FlutterMap));
        await tester.tapAt(at);
        await tester.pump(const Duration(milliseconds: 500));
        await tester.pumpAndSettle();
        await unfold(tester);
        final marker = tester.getRect(find.byKey(const Key('tapMarker')));
        final sheet = tester.getRect(find.byKey(const Key('chartPanel')));
        expect(marker.bottom, lessThanOrEqualTo(sheet.top));
      });

      testWidgets('in_the_sidebar_it_keeps_the_pages_margin_$name', (
        tester,
      ) async {
        asLinux();
        api.objectsAtResult = answer([_buoy, _depth]);
        await pumpApp(tester, density, screen: const Size(1400, 900));
        await tapChart(tester);
        await tester.pumpAndSettle();
        final side = tester.getRect(find.byKey(const Key('sidebar')));
        for (final words in ['Red buoy', 'Details']) {
          expect(
            tester.getRect(find.text(words)).left - side.left,
            closeTo(sizes.pagePad, 1.5),
            reason: words,
          );
        }
      });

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
        // The name first, what it is, and the depth there.
        expect(find.text('Gong 4'), findsOneWidget);
        expect(find.text('Red buoy'), findsOneWidget);
        expect(find.text('5 to 10 m'), findsOneWidget);
        await unfold(tester);
        expect(find.text('Type: Lateral buoy'), findsOneWidget);
        expect(find.text('Depth area'), findsOneWidget);
        expect(
          find.text('US5NY1BE · edition 3 · update 2 · 1:22000'),
          findsOneWidget,
        );
        expect(tester.takeException(), isNull);
      });

      // A danger says its own depth first, then the depth around it.
      for (final (what, danger, above) in const [
        (
          'known',
          ChartObjectDto(
            classAcronym: 'UWTROC',
            className: 'Underwater rock',
            prim: 'point',
            attributes: [],
            soundingM: 2,
            waterLevel: 'Always under water',
          ),
          ['2 m', 'Depth over it', 'Always under water'],
        ),
        (
          'not_known',
          ChartObjectDto(
            classAcronym: 'WRECKS',
            className: 'Wreck',
            prim: 'point',
            attributes: [],
            depthUnknown: true,
          ),
          ['Not known', 'Depth over it'],
        ),
        (
          'level_only',
          ChartObjectDto(
            classAcronym: 'OBSTRN',
            className: 'Obstruction',
            prim: 'point',
            attributes: [],
            waterLevel: 'Covers and uncovers',
          ),
          ['Covers and uncovers'],
        ),
      ]) {
        testWidgets('danger_depth_${what}_$name', (tester) async {
          asLinux();
          api.objectsAtResult = answer([danger, _depth]);
          await pumpApp(tester, density);
          await tapChart(tester);
          await tester.pumpAndSettle();
          final order = [...above, '5 to 10 m', 'Depth around it'];
          var last = double.negativeInfinity;
          for (final words in order) {
            expect(find.text(words), findsOneWidget, reason: words);
            final y = tester.getTopLeft(find.text(words)).dy;
            expect(y, greaterThan(last), reason: words);
            last = y;
          }
          expect(find.text('Depth here'), findsNothing);
          if (what == 'level_only') {
            expect(find.text('Depth over it'), findsNothing);
          }
          // In the same large style as a depth, with no caption of its own.
          if (danger.waterLevel case final level?) {
            expect(
              tester.widget<Text>(find.text(level)).style,
              tester.widget<Text>(find.text('5 to 10 m')).style,
            );
          }
        });
      }

      testWidgets('other_objects_keep_depth_here_$name', (tester) async {
        asLinux();
        api.objectsAtResult = answer([_buoy, _depth]);
        await pumpApp(tester, density);
        await tapChart(tester);
        expect(find.text('Depth here'), findsOneWidget);
        expect(find.text('Depth around it'), findsNothing);
        expect(find.text('Not known'), findsNothing);
      });

      testWidgets('also_here_says_what_a_danger_lacks_$name', (tester) async {
        asLinux();
        api.objectsAtResult = answer([
          _buoy,
          const ChartObjectDto(
            classAcronym: 'UWTROC',
            className: 'Underwater rock',
            prim: 'point',
            attributes: [],
            notice: true,
            depthUnknown: true,
          ),
          const ChartObjectDto(
            classAcronym: 'WRECKS',
            className: 'Wreck',
            prim: 'point',
            attributes: [],
            notice: true,
            soundingM: 3,
            waterLevel: 'Covers and uncovers',
          ),
        ]);
        await pumpApp(tester, density);
        await tapChart(tester);
        expect(
          find.text(
            'Also here: Underwater rock, depth not known; '
            'Wreck, 3 m, covers and uncovers',
          ),
          findsOneWidget,
        );
      });

      testWidgets('unknown_scale_shown_as_unknown_$name', (tester) async {
        asLinux();
        api.objectsAtResult = answer([_depth], scale: null);
        await pumpApp(tester, density);
        await rightClick(tester);
        await info(tester);
        await unfold(tester);

        expect(
          find.text('US5NY1BE · edition 3 · update 2 · scale unknown'),
          findsOneWidget,
        );
        expect(find.textContaining('null'), findsNothing);
      });

      testWidgets('long_list_leaves_banners_in_view_$name', (tester) async {
        asLinux();
        // Tall and short (a phone on its side) screens.
        for (final screen in const [Size(800, 1200), Size(800, 480)]) {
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
            gpsOff: ValueNotifier(GpsOff.locationOff),
          );
          await rightClick(tester);
          await tester.pumpAndSettle();
          await info(tester);

          await unfold(tester);
          final sheet = find.byKey(const Key('chartPanel'));
          expect(sheet, findsOneWidget);
          final strips = [
            find.text('SIMULATOR — not real GPS'),
            find.byKey(const Key('gpsOffBanner')),
          ];
          // Never over a strip: under them, or beside them.
          final panel = tester.getRect(sheet);
          for (final strip in strips) {
            expect(strip, findsOneWidget);
            expect(
              panel.overlaps(tester.getRect(strip)),
              isFalse,
              reason: '$screen',
            );
          }
          // Upright it leaves some chart; on its side the chart is beside it.
          if (screen.height > screen.width) {
            expect(
              panel.height,
              lessThanOrEqualTo(screen.height * sizes.sheetMaxScreenFraction),
              reason: '$screen',
            );
          }
          // The list scrolls inside the sheet.
          expect(find.text('Depth area 49'), findsNothing);
          await tester.scrollUntilVisible(
            find.text('Depth area 49'),
            200,
            scrollable: find.descendant(
              of: find.byType(ChartObjectsSheet),
              matching: find.byType(Scrollable),
            ),
          );
          expect(find.text('Depth area 49'), findsOneWidget);
          expect(tester.takeException(), isNull);
          // Close the sheet for the next screen size.
          Navigator.of(tester.element(find.byType(ChartObjectsSheet))).pop();
          await tester.pumpAndSettle();
        }
      });

      testWidgets('tap_while_editing_route_adds_point_not_sheet_$name', (
        tester,
      ) async {
        asLinux();
        api.objectsAtResult = answer([_buoy]);
        await pumpApp(tester, density);
        await newRouteFromMenu(tester);

        await tapChart(tester, const Offset(-100, -100));
        await tapChart(tester, const Offset(100, 100));

        expect(api.objectsAtRequests, isEmpty);
        expect(find.byType(ChartObjectsSheet), findsNothing);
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
        expect(find.byType(ChartObjectsSheet), findsNothing);
      });

      testWidgets('objects_error_shows_nothing_$name', (tester) async {
        asLinux();
        api.onObjectsAt = (_, _) => Future.error(StateError('no engine'));
        await pumpApp(tester, density);
        await tapChart(tester);

        expect(api.objectsAtRequests, hasLength(1));
        expect(find.byType(ChartObjectsSheet), findsNothing);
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
        // Open water: only the menu's Info shows it.
        await rightClick(tester, const Offset(100, 0));
        expect(api.objectsAtRequests, hasLength(2));

        // The second answer arrives first, the first one last.
        second.complete(answer([_depth]));
        await tester.pumpAndSettle();
        await info(tester);
        expect(find.text('5 to 10 m'), findsOneWidget);
        first.complete(answer([_buoy]));
        await tester.pumpAndSettle();
        expect(find.text('Gong 4'), findsNothing);
        expect(find.text('5 to 10 m'), findsOneWidget);
      });

      testWidgets('first_answer_late_is_dropped_$name', (tester) async {
        asLinux();
        final first = Completer<ObjectsAtDto>();
        final second = Completer<ObjectsAtDto>();
        final pending = [first, second];
        api.onObjectsAt = (_, _) => pending.removeAt(0).future;
        await pumpApp(tester, density);
        await tapChart(tester, const Offset(-100, 0));
        // Open water: only the menu's Info shows it.
        await rightClick(tester, const Offset(100, 0));

        // The first answer arrives while the second is still out.
        first.complete(answer([_buoy]));
        await tester.pumpAndSettle();
        expect(find.byType(ChartObjectsSheet), findsNothing);
        second.complete(answer([_depth]));
        await tester.pumpAndSettle();
        await info(tester);
        expect(find.text('5 to 10 m'), findsOneWidget);
        expect(find.text('Gong 4'), findsNothing);
      });

      testWidgets('expanding_shows_attributes_and_text_$name', (tester) async {
        asLinux();
        api.objectsAtResult = answer([_buoy, _depth]);
        await pumpApp(tester, density);
        await tapChart(tester);

        await tester.pumpAndSettle();
        expect(find.text('Colour: red'), findsNothing);
        await unfold(tester);
        expect(find.text('Colour: red'), findsOneWidget);
        expect(find.text('Buoy shape: pillar'), findsOneWidget);
        expect(find.text('Fl R 4s'), findsOneWidget);
        // Another object opens on its own row.
        expect(find.text('Depth range 1: 5'), findsNothing);
        await tester.ensureVisible(find.text('Depth area'));
        await tester.pumpAndSettle();
        await tester.tap(find.text('Depth area'));
        await tester.pumpAndSettle();
        expect(find.text('Depth range 1: 5'), findsOneWidget);
      });

      testWidgets('warning_shown_for_out_of_date_cell_$name', (tester) async {
        asLinux();
        api.objectsAtResult = answer([
          _depth,
        ], warning: 'US5NY1BE.002 failed: may be out of date');
        await pumpApp(tester, density);
        await rightClick(tester);
        await info(tester);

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

        await unfold(tester);
        final min = density == UiDensity.compact ? 40.0 : 48.0;
        for (final title in ['Details', 'Depth area']) {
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
        await unfold(tester);

        final sheet = find.byKey(const Key('chartPanel'));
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

  // ---- CM93 areas in the sheet ----

  const area1 = Cm93AreaDto(
    key: 'set|D 1',
    label: 'D 1',
    scale: 100000,
    year: 2015,
    eastM: 30,
    northM: -20,
    wgsEastM: 4,
    wgsNorthM: -5,
  );
  const area2 = Cm93AreaDto(
    key: 'set|E 2',
    label: 'E 2',
    scale: 50000,
    year: 2015,
    eastM: 0,
    northM: 0,
  );
  const wreck = ChartObjectDto(
    classAcronym: 'WRECKS',
    className: 'Wreck',
    prim: 'point',
    attributes: [],
    areaIndex: 0,
  );
  const rock = ChartObjectDto(
    classAcronym: 'UWTROC',
    className: 'Rock',
    prim: 'point',
    attributes: [],
    areaIndex: 1,
  );
  const cm93Cell = CellSummaryDto(
    name: 'D1',
    edition: 2015,
    update: 0,
    issueDate: '',
    scale: 100000,
    sourceLabel: 'CM93 (not official), D 1, 2015',
  );

  for (final linux in [false, true]) {
    for (final density in UiDensity.values) {
      for (final view in const [Size(360, 740), Size(1280, 800)]) {
        final name =
            '${density.name}${linux ? '_on_linux' : ''}_${view.width.toInt()}';
        final sizes = DhruvaSizes.forDensity(density);

        void asLinux() {
          if (!linux) return;
          debugDefaultTargetPlatformOverride = TargetPlatform.linux;
          addTearDown(() => debugDefaultTargetPlatformOverride = null);
        }

        Future<void> pumpSheet(
          WidgetTester tester,
          List<ChartObjectDto> objects,
          List<Cm93AreaDto> areas, {
          CellSummaryDto cell = cm93Cell,
          ColourModeDto mode = ColourModeDto.day,
          void Function(Cm93AreaDto)? onAdjust,
          double? height,
        }) async {
          tester.view.physicalSize = Size(view.width, height ?? view.height);
          tester.view.devicePixelRatio = 1;
          addTearDown(tester.view.reset);
          await tester.pumpWidget(
            MaterialApp(
              theme: DhruvaTheme.of(mode, density: density),
              home: Scaffold(
                body: ChartObjectsSheet(
                  cell: cell,
                  objects: objects,
                  areas: areas,
                  onAdjust: onAdjust,
                ),
              ),
            ),
          );
          await tester.pump(const Duration(milliseconds: 100));
          await unfold(tester);
        }

        testWidgets('cm93_objects_grouped_by_area_$name', (tester) async {
          asLinux();
          // An ENC object has no area: it stays first, then the groups.
          await pumpSheet(
            tester,
            [rock, _depth, wreck],
            [area1, area2],
            onAdjust: (_) {},
            height: 2000,
          );
          final h1 = find.text('CM93 area D 1 · 1:100000', skipOffstage: false);
          final h2 = find.text('CM93 area E 2 · 1:50000', skipOffstage: false);
          expect(h1, findsOneWidget);
          expect(h2, findsOneWidget);
          Finder any(String t) => find.text(t, skipOffstage: false);
          final depth = tester.getTopLeft(any('Depth area')).dy;
          final y1 = tester.getTopLeft(h1).dy;
          final w = tester.getTopLeft(any('Wreck')).dy;
          final y2 = tester.getTopLeft(h2).dy;
          final r = tester.getTopLeft(any('Rock')).dy;
          expect(depth, lessThan(y1));
          expect(y1, lessThan(w));
          expect(w, lessThan(y2));
          expect(y2, lessThan(r));
          expect(
            find.text('Adjust position', skipOffstage: false),
            findsNWidgets(2),
          );
          expect(tester.takeException(), isNull);
        });

        testWidgets('adjust_button_tap_target_$name', (tester) async {
          asLinux();
          final tapped = <Cm93AreaDto>[];
          await pumpSheet(tester, [wreck], [area1], onAdjust: tapped.add);
          final button = find.widgetWithText(OutlinedButton, 'Adjust position');
          final size = tester.getSize(button);
          final min = density == UiDensity.compact ? 40.0 : 48.0;
          expect(size.height, greaterThanOrEqualTo(min));
          expect(size.height, greaterThanOrEqualTo(sizes.smallButton));
          expect(size.width, greaterThanOrEqualTo(min));
          await tester.tap(button);
          expect(tapped, [area1]);
        });

        testWidgets('adjusted_text_signs_$name', (tester) async {
          asLinux();
          const a = Cm93AreaDto(
            key: 'k1',
            label: 'D 1',
            scale: 100000,
            year: 2015,
            eastM: 30,
            northM: -20,
          );
          const b = Cm93AreaDto(
            key: 'k2',
            label: 'E 2',
            scale: 50000,
            year: 2015,
            eastM: 0,
            northM: 5,
          );
          const c = Cm93AreaDto(
            key: 'k3',
            label: 'F 3',
            scale: 20000,
            year: 2015,
            eastM: -7.4,
            northM: 0.2,
          );
          const zero = Cm93AreaDto(
            key: 'k4',
            label: 'G 4',
            scale: 7500,
            year: 2015,
            eastM: 0,
            northM: 0,
          );
          const objs = [
            ChartObjectDto(
              classAcronym: 'A',
              className: 'A',
              prim: 'point',
              attributes: [],
              areaIndex: 0,
            ),
            ChartObjectDto(
              classAcronym: 'B',
              className: 'B',
              prim: 'point',
              attributes: [],
              areaIndex: 1,
            ),
            ChartObjectDto(
              classAcronym: 'C',
              className: 'C',
              prim: 'point',
              attributes: [],
              areaIndex: 2,
            ),
            ChartObjectDto(
              classAcronym: 'Z',
              className: 'Z',
              prim: 'point',
              attributes: [],
              areaIndex: 3,
            ),
          ];
          await pumpSheet(tester, objs, [a, b, c, zero]);
          expect(
            find.text('Position adjusted by you: 30 m E, 20 m S (area D 1)'),
            findsOneWidget,
          );
          expect(
            find.text('Position adjusted by you: 5 m N (area E 2)'),
            findsOneWidget,
          );
          expect(
            find.text('Position adjusted by you: 7 m W (area F 3)'),
            findsOneWidget,
          );
          expect(find.textContaining('Position adjusted'), findsNWidgets(3));
        });

        testWidgets('rounding_edges_$name', (tester) async {
          asLinux();
          const up = Cm93AreaDto(
            key: 'r1',
            label: 'D 1',
            scale: 100000,
            year: 2015,
            eastM: -0.4,
            northM: 0.5,
          );
          const none = Cm93AreaDto(
            key: 'r2',
            label: 'E 2',
            scale: 50000,
            year: 2015,
            eastM: -0.4,
            northM: -0.4,
          );
          const objs = [
            ChartObjectDto(
              classAcronym: 'A',
              className: 'A',
              prim: 'point',
              attributes: [],
              areaIndex: 0,
            ),
            ChartObjectDto(
              classAcronym: 'B',
              className: 'B',
              prim: 'point',
              attributes: [],
              areaIndex: 1,
            ),
          ];
          await pumpSheet(tester, objs, [up, none]);
          expect(
            find.text('Position adjusted by you: 1 m N (area D 1)'),
            findsOneWidget,
          );
          expect(find.textContaining('Position adjusted'), findsOneWidget);
        });

        testWidgets('wgs_shift_row_$name', (tester) async {
          asLinux();
          await pumpSheet(tester, [wreck, rock], [area1, area2]);
          expect(
            find.text("Chart's own WGS 84 shift: 4 m E, 5 m S (area D 1)"),
            findsOneWidget,
          );
          expect(find.textContaining('WGS 84 shift'), findsOneWidget);
        });

        testWidgets('source_label_shown_$name', (tester) async {
          asLinux();
          await pumpSheet(tester, [wreck], [area1]);
          expect(find.text('CM93 (not official), D 1, 2015'), findsOneWidget);
          // An ENC cell shows its own line, and no source label.
          await pumpSheet(
            tester,
            [_depth],
            const [],
            cell: const CellSummaryDto(
              name: 'US5NY1BE',
              edition: 3,
              update: 2,
              issueDate: '20260101',
              scale: 22000,
            ),
          );
          expect(
            find.text('US5NY1BE · edition 3 · update 2 · 1:22000'),
            findsOneWidget,
          );
          expect(find.textContaining('CM93'), findsNothing);
        });

        testWidgets('night_no_white_$name', (tester) async {
          asLinux();
          await pumpSheet(
            tester,
            [_depth, wreck],
            [area1],
            mode: ColourModeDto.night,
            onAdjust: (_) {},
          );
          final texts = find.byType(RichText).evaluate();
          expect(texts, isNotEmpty);
          void check(Color? c, String what) {
            if (c == null) return;
            final r = c.r * 255, g = c.g * 255, b = c.b * 255;
            expect(r >= g && r >= b, isTrue, reason: '$what $c');
            expect(r >= 180 && g >= 180 && b >= 180, isFalse, reason: what);
          }

          for (final e in texts) {
            final rt = e.widget as RichText;
            check(rt.text.style?.color, rt.text.toPlainText());
          }
          for (final e in find.byType(Icon).evaluate()) {
            final icon = e.widget as Icon;
            check(icon.color ?? IconTheme.of(e).color, 'icon ${icon.icon}');
          }
        });
      }
    }
  }
}
