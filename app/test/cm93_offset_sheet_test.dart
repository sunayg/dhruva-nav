// SPDX-License-Identifier: GPL-3.0-or-later

// The CM93 offset sheet: East and North in whole metres, nudge buttons, a
// live outline on the chart, Save / Cancel / Reset. Every test runs in both
// UI sizes, as Android and as Linux, at phone width and at desktop width.

import 'package:dhruva/app.dart';
import 'package:dhruva/engine/engine_api.dart';
import 'package:dhruva/map/cm93_offset_sheet.dart';
import 'package:dhruva/settings/ui_prefs.dart';
import 'package:dhruva/theme.dart';
import 'package:flutter/foundation.dart';
import 'package:flutter_map/flutter_map.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:latlong2/latlong.dart';
import 'package:material_ui/material_ui.dart';

import 'fakes/fake_engine_api.dart';

const _area = Cm93AreaDto(
  key: 'set|D 1',
  label: 'D 1',
  scale: 100000,
  year: 2015,
  eastM: 30.4,
  northM: -20.2,
  wgsEastM: 4,
  wgsNorthM: -5,
);

const _east = ValueKey('cm93East');
const _north = ValueKey('cm93North');
const _eastField = ValueKey('cm93EastField');
const _northField = ValueKey('cm93NorthField');
const _error = ValueKey('cm93Error');

/// An engine that cannot draw an outline once [refuse] is set.
class _NullOutlineApi extends FakeEngineApi {
  bool refuse = false;

  @override
  Future<List<LatLonDto>?> cm93AreaOutline(
    String key,
    double eastM,
    double northM,
  ) async {
    if (refuse) return null;
    return super.cm93AreaOutline(key, eastM, northM);
  }
}

void main() {
  late FakeEngineApi api;
  late ValueNotifier<List<LatLng>?> outline;

  setUp(() {
    api = FakeEngineApi();
    outline = ValueNotifier(null);
  });
  tearDown(() {
    api.close();
    outline.dispose();
  });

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

        // A page with an Open button; the sheet opens on its Scaffold.
        Future<void> openSheet(
          WidgetTester tester, {
          ColourModeDto mode = ColourModeDto.day,
          Cm93AreaDto area = _area,
          EngineApi? engine,
        }) async {
          tester.view.physicalSize = view;
          tester.view.devicePixelRatio = 1;
          addTearDown(tester.view.reset);
          await tester.pumpWidget(
            MaterialApp(
              theme: DhruvaTheme.of(mode, density: density),
              home: Scaffold(
                body: Builder(
                  builder: (context) => TextButton(
                    onPressed: () => showCm93OffsetSheet(
                      context,
                      engine ?? api,
                      area,
                      outline,
                    ),
                    child: const Text('Open'),
                  ),
                ),
              ),
            ),
          );
          await tester.tap(find.text('Open'));
          await tester.pump();
          await tester.pump(const Duration(milliseconds: 500));
        }

        Future<void> tapText(WidgetTester tester, Finder f) async {
          await tester.ensureVisible(f);
          await tester.pump();
          await tester.tap(f);
          await tester.pump();
        }

        Finder step(Key row, String label) =>
            find.descendant(of: find.byKey(row), matching: find.text(label));

        String fieldText(WidgetTester tester, Key field) =>
            tester.widget<TextField>(find.byKey(field)).controller!.text;

        Future<void> type(WidgetTester tester, Key field, String text) async {
          await tester.ensureVisible(find.byKey(field));
          await tester.pump();
          await tester.enterText(find.byKey(field), text);
          await tester.pump();
        }

        Future<void> unfocus(WidgetTester tester) async {
          FocusManager.instance.primaryFocus?.unfocus();
          await tester.pump(const Duration(milliseconds: 100));
        }

        testWidgets('starts_at_rounded_values_$name', (tester) async {
          asLinux();
          await openSheet(tester);
          expect(find.text('CM93 area D 1 · 1:100000'), findsOneWidget);
          expect(fieldText(tester, _eastField), '30');
          expect(fieldText(tester, _northField), '-20');
          expect(find.textContaining("Chart's own WGS 84 shift"), findsOne);
        });

        testWidgets('buttons_step_and_clamp_$name', (tester) async {
          asLinux();
          await openSheet(tester);
          await tapText(tester, step(_east, '+10'));
          expect(fieldText(tester, _eastField), '40');
          await tapText(tester, step(_east, '−1'));
          expect(fieldText(tester, _eastField), '39');
          await tapText(tester, step(_north, '−100'));
          expect(fieldText(tester, _northField), '-120');
          for (var i = 0; i < 101; i++) {
            await tapText(tester, step(_east, '+100'));
          }
          expect(fieldText(tester, _eastField), '10000');
          for (var i = 0; i < 101; i++) {
            await tapText(tester, step(_north, '−100'));
          }
          expect(fieldText(tester, _northField), '-10000');
          await tapText(tester, find.text('Save'));
          expect(api.cm93OffsetCalls, [('set|D 1', 10000.0, -10000.0)]);
        });

        testWidgets('typing_bad_values_$name', (tester) async {
          asLinux();
          await openSheet(tester);
          for (final bad in ['abc', '', '-']) {
            await type(tester, _eastField, bad);
            await unfocus(tester);
            expect(fieldText(tester, _eastField), '30', reason: 'typed "$bad"');
          }
          await type(tester, _northField, '20000');
          await unfocus(tester);
          expect(fieldText(tester, _northField), '10000');
          await type(tester, _northField, '-20000');
          await unfocus(tester);
          expect(fieldText(tester, _northField), '-10000');
          await type(tester, _eastField, '-15');
          await unfocus(tester);
          expect(fieldText(tester, _eastField), '-15');
          // Whatever was typed, no bad value reached the engine.
          for (final (_, e, n) in api.cm93OutlineCalls) {
            expect(e.isFinite && e.abs() <= 10000, isTrue, reason: '$e');
            expect(n.isFinite && n.abs() <= 10000, isTrue, reason: '$n');
          }
          await tapText(tester, find.text('Save'));
          expect(api.cm93OffsetCalls, [('set|D 1', -15.0, -10000.0)]);
        });

        testWidgets('save_calls_engine_once_with_values_$name', (tester) async {
          asLinux();
          await openSheet(tester);
          await tapText(tester, step(_east, '+10'));
          await tapText(tester, step(_north, '−1'));
          await tapText(tester, find.text('Save'));
          await tester.pump(const Duration(milliseconds: 500));
          expect(api.cm93OffsetCalls, [('set|D 1', 40.0, -21.0)]);
          expect(find.text('Save'), findsNothing);
          expect(outline.value, isNull);
        });

        testWidgets('cancel_saves_nothing_$name', (tester) async {
          asLinux();
          await openSheet(tester);
          await tapText(tester, step(_east, '+100'));
          await tapText(tester, find.text('Cancel'));
          await tester.pump(const Duration(milliseconds: 500));
          expect(api.cm93OffsetCalls, isEmpty);
          expect(find.text('Save'), findsNothing);
          expect(outline.value, isNull);
        });

        testWidgets('reset_then_save_sends_zero_$name', (tester) async {
          asLinux();
          await openSheet(tester);
          await tapText(tester, find.text('Reset to 0'));
          expect(fieldText(tester, _eastField), '0');
          expect(fieldText(tester, _northField), '0');
          // Reset alone saves nothing.
          expect(api.cm93OffsetCalls, isEmpty);
          await tapText(tester, find.text('Save'));
          expect(api.cm93OffsetCalls, [('set|D 1', 0.0, 0.0)]);
        });

        testWidgets('outline_updates_and_clears_on_close_$name', (
          tester,
        ) async {
          asLinux();
          await openSheet(tester);
          final first = outline.value;
          expect(first, isNotNull);
          expect(first, hasLength(4));
          await tapText(tester, step(_east, '+100'));
          final moved = outline.value!;
          expect(moved.first.longitude, greaterThan(first!.first.longitude));
          expect(api.cm93OutlineCalls.last, ('set|D 1', 130.0, -20.0));
          await tapText(tester, find.text('Cancel'));
          await tester.pump(const Duration(milliseconds: 500));
          expect(outline.value, isNull);
        });

        testWidgets('no_outline_answer_keeps_last_$name', (tester) async {
          asLinux();
          final nullApi = _NullOutlineApi();
          addTearDown(nullApi.close);
          await openSheet(tester, engine: nullApi);
          final first = outline.value;
          expect(first, isNotNull);
          nullApi.refuse = true;
          await tapText(tester, step(_east, '+10'));
          expect(outline.value, first);
        });

        testWidgets('save_error_keeps_sheet_open_$name', (tester) async {
          asLinux();
          api.cm93OffsetError = 'disk full';
          await openSheet(tester);
          await tapText(tester, step(_east, '+10'));
          await tapText(tester, find.text('Save'));
          await tester.pump(const Duration(milliseconds: 500));
          expect(find.text('Could not save: disk full'), findsOneWidget);
          expect(find.byKey(_error), findsOneWidget);
          expect(find.text('Save'), findsOneWidget);
          expect(outline.value, isNotNull);
          expect(fieldText(tester, _eastField), '40');
          // Another try works once the engine does.
          api.cm93OffsetError = null;
          await tapText(tester, find.text('Save'));
          await tester.pump(const Duration(milliseconds: 500));
          expect(find.text('Save'), findsNothing);
          expect(outline.value, isNull);
        });

        testWidgets('wraps_at_360dp_$name', (tester) async {
          asLinux();
          await openSheet(tester);
          expect(tester.takeException(), isNull);
          final minimum = sizes.smallButton;
          for (final b in [
            ...tester.widgetList(find.byType(OutlinedButton)),
            ...tester.widgetList(find.byType(TextButton)),
            ...tester.widgetList(find.byType(FilledButton)),
          ]) {
            expect(b, isNotNull);
          }
          for (final f in [
            find.byType(OutlinedButton),
            find.byType(FilledButton),
          ]) {
            for (final e in f.evaluate()) {
              final size = tester.getSize(
                find.byElementPredicate((x) => x == e),
              );
              expect(size.width, greaterThanOrEqualTo(minimum), reason: '$e');
              expect(size.height, greaterThanOrEqualTo(minimum), reason: '$e');
            }
          }
          for (final label in ['−100', '−10', '−1', '+1', '+10', '+100']) {
            final r = tester.getRect(step(_east, label));
            expect(r.right, lessThanOrEqualTo(view.width), reason: label);
            expect(r.left, greaterThanOrEqualTo(0), reason: label);
          }
          // The sheet leaves the chart room: at most the allowed fraction.
          final sheet = tester.getRect(find.byKey(const ValueKey('cm93Sheet')));
          expect(
            sheet.height,
            lessThanOrEqualTo(view.height * sizes.sheetMaxScreenFraction + 0.5),
          );
        });

        testWidgets('night_no_white_$name', (tester) async {
          asLinux();
          const white = Color(0xFFFFFFFF);
          api.cm93OffsetError = 'disk full';
          await openSheet(tester, mode: ColourModeDto.night);
          await tapText(tester, find.text('Save'));
          await tester.pump(const Duration(milliseconds: 300));
          final root = find.byKey(const ValueKey('cm93Sheet'));
          expect(root, findsOneWidget);
          for (final t in tester.widgetList<RichText>(
            find.descendant(of: root, matching: find.byType(RichText)),
          )) {
            expect(t.text.style?.color, isNot(white), reason: '${t.text}');
          }
          for (final e
              in find
                  .descendant(of: root, matching: find.byType(EditableText))
                  .evaluate()) {
            expect((e.widget as EditableText).style.color, isNot(white));
          }
          for (final e
              in find
                  .descendant(of: root, matching: find.byType(Material))
                  .evaluate()) {
            expect((e.widget as Material).color, isNot(white));
          }
          for (final e
              in find
                  .descendant(of: root, matching: find.byType(DecoratedBox))
                  .evaluate()) {
            final d = (e.widget as DecoratedBox).decoration;
            if (d is BoxDecoration) expect(d.color, isNot(white));
          }
        });
      }
    }
  }

  // ---- From the chart screen ----

  const cell = CellSummaryDto(
    name: 'D1',
    edition: 2015,
    update: 0,
    issueDate: '',
    scale: 100000,
    sourceLabel: 'CM93 (not official), D 1, 2015',
  );
  const wreck = ChartObjectDto(
    classAcronym: 'WRECKS',
    className: 'Wreck',
    prim: 'point',
    attributes: [],
    areaIndex: 0,
  );

  for (final linux in [false, true]) {
    for (final density in UiDensity.values) {
      for (final view in const [Size(360, 740), Size(1280, 800)]) {
        final name =
            '${density.name}${linux ? '_on_linux' : ''}_${view.width.toInt()}';
        testWidgets('chart_screen_opens_sheet_from_object_sheet_$name', (
          tester,
        ) async {
          if (linux) {
            debugDefaultTargetPlatformOverride = TargetPlatform.linux;
            addTearDown(() => debugDefaultTargetPlatformOverride = null);
          }
          api.objectsAtResult = const ObjectsAtDto(
            cell: cell,
            objects: [wreck],
            areas: [_area],
          );
          tester.view.physicalSize = view;
          tester.view.devicePixelRatio = 1;
          addTearDown(tester.view.reset);
          await tester.pumpWidget(
            DhruvaApp(
              api: api,
              initialMode: ColourModeDto.day,
              initialSize: density == UiDensity.compact
                  ? UiSize.compact
                  : UiSize.comfortable,
            ),
          );
          await tester.pump(const Duration(milliseconds: 100));
          // No outline layer until a sheet is open.
          expect(find.byType(PolylineLayer), findsNothing);
          await tester.tapAt(
            tester.getCenter(find.byType(FlutterMap)) + const Offset(0, -80),
          );
          await tester.pump();
          await tester.pump(const Duration(milliseconds: 500));
          await tester.pump(const Duration(milliseconds: 500));
          final adjust = find.text('Adjust position');
          await tester.ensureVisible(adjust);
          await tester.pump();
          await tester.tap(adjust);
          await tester.pump();
          await tester.pump(const Duration(milliseconds: 600));
          await tester.pump(const Duration(milliseconds: 600));
          await tester.pump(const Duration(milliseconds: 600));
          // The modal objects sheet is gone; the offset sheet is up.
          expect(find.text('Chart objects'), findsNothing);
          expect(find.text('CM93 area D 1 · 1:100000'), findsOneWidget);
          expect(find.byKey(_east), findsOneWidget);
          // The outline is drawn, closed, on the chart.
          final layer = tester.widget<PolylineLayer>(
            find.byType(PolylineLayer),
          );
          final pts = layer.polylines.single.points;
          expect(pts.first, pts.last);
          expect(pts, hasLength(5));
          // The chart stays pannable: no modal barrier is up.
          expect(
            find.byType(ModalBarrier).evaluate().where((e) {
              final b = e.widget as ModalBarrier;
              return b.dismissible && b.color != null;
            }),
            isEmpty,
          );
          // Cancel takes the outline away.
          await tester.ensureVisible(find.text('Cancel'));
          await tester.pump();
          await tester.tap(find.text('Cancel'));
          await tester.pump(const Duration(milliseconds: 600));
          expect(find.byType(PolylineLayer), findsNothing);
          expect(api.cm93OffsetCalls, isEmpty);
        });
      }
    }
  }
}
