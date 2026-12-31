// SPDX-License-Identifier: GPL-3.0-or-later

// The CM93 offset sheet: East and North in whole metres, nudge buttons, a
// live outline on the chart, Save / Cancel / Reset. Every test runs in both
// UI sizes, as Android and as Linux, at phone width and at desktop width.

import 'dart:async';

import 'package:dhruva/app.dart';
import 'package:dhruva/engine/engine_api.dart';
import 'package:dhruva/layout/wide.dart';
import 'package:dhruva/map/chart_objects_sheet.dart';
import 'package:dhruva/map/cm93_offset_sheet.dart';
import 'package:dhruva/settings/ui_prefs.dart';
import 'package:dhruva/theme.dart';
import 'package:dhruva/widgets/simulator_banner.dart';
import 'package:flutter/foundation.dart';
import 'package:flutter/services.dart';
import 'package:flutter_map/flutter_map.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:latlong2/latlong.dart';
import 'package:material_ui/material_ui.dart';

import 'package:dhruva_fakes/fake_engine_api.dart';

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

/// An engine whose next outline answer is held until [hold] completes.
class _HeldApi extends FakeEngineApi {
  Completer<List<LatLonDto>?>? hold;

  @override
  Future<List<LatLonDto>?> cm93AreaOutline(
    String key,
    double eastM,
    double northM,
  ) {
    final h = hold;
    if (h != null) return h.future;
    return super.cm93AreaOutline(key, eastM, northM);
  }
}

/// A half panel may not have built the list that far yet.
Future<void> reach(WidgetTester tester, Finder f) async {
  if (f.evaluate().isNotEmpty) return;
  await tester.scrollUntilVisible(
    f,
    100,
    scrollable: find.descendant(
      of: find.byType(ChartObjectsSheet),
      matching: find.byType(Scrollable),
    ),
  );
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

        testWidgets('late_outline_answer_after_close_is_dropped_$name', (
          tester,
        ) async {
          asLinux();
          final held = _HeldApi();
          addTearDown(held.close);
          await openSheet(tester, engine: held);
          expect(outline.value, isNotNull);
          final completer = Completer<List<LatLonDto>?>();
          held.hold = completer;
          await tapText(tester, step(_east, '+10'));
          await tapText(tester, find.text('Cancel'));
          // The sheet is still on screen, leaving; the answer comes late.
          await tester.pump(const Duration(milliseconds: 50));
          expect(outline.value, isNull);
          completer.complete([const LatLonDto(lat: 40, lon: -74)]);
          await tester.pump(const Duration(milliseconds: 50));
          await tester.pump(const Duration(milliseconds: 600));
          expect(outline.value, isNull);
        });

        testWidgets('old_sheet_answer_never_sets_new_outline_$name', (
          tester,
        ) async {
          asLinux();
          tester.view.physicalSize = view;
          tester.view.devicePixelRatio = 1;
          addTearDown(tester.view.reset);
          final held = _HeldApi();
          addTearDown(held.close);
          late BuildContext ctx;
          await tester.pumpWidget(
            MaterialApp(
              theme: DhruvaTheme.of(ColourModeDto.day, density: density),
              home: Scaffold(
                body: Builder(
                  builder: (context) {
                    ctx = context;
                    return const SizedBox.expand();
                  },
                ),
              ),
            ),
          );
          // Area A's first outline answer is held.
          final aAnswer = Completer<List<LatLonDto>?>();
          held.hold = aAnswer;
          unawaited(showCm93OffsetSheet(ctx, held, _area, outline));
          await tester.pump();
          await tester.pump(const Duration(milliseconds: 500));
          expect(outline.value, isNull);
          final aIsOpen = tester
              .widget<Cm93OffsetSheet>(find.byType(Cm93OffsetSheet))
              .isOpen;
          expect(aIsOpen(), isTrue);
          // Area B's sheet replaces it and draws its own outline.
          held.hold = null;
          const areaB = Cm93AreaDto(
            key: 'set|D 2',
            label: 'D 2',
            scale: 100000,
            year: 2015,
            eastM: 500,
            northM: 500,
          );
          unawaited(showCm93OffsetSheet(ctx, held, areaB, outline));
          await tester.pump();
          await tester.pump(const Duration(milliseconds: 20));
          final bOutline = outline.value;
          expect(bOutline, isNotNull);
          expect(held.cm93OutlineCalls.last, ('set|D 2', 500.0, 500.0));
          // A's sheet no longer counts as open, so its answer is dropped.
          expect(aIsOpen(), isFalse);
          aAnswer.complete([const LatLonDto(lat: 1, lon: 1)]);
          await tester.pump();
          expect(outline.value, same(bOutline));
          await tester.pump(const Duration(milliseconds: 600));
          expect(outline.value, same(bOutline));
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
        // The chart screen with the offset sheet open on it.
        Future<void> openFromChart(
          WidgetTester tester, {
          Offset by = const Offset(0, -80),
        }) async {
          if (linux) {
            debugDefaultTargetPlatformOverride = TargetPlatform.linux;
            addTearDown(() => debugDefaultTargetPlatformOverride = null);
          }
          api.objectsAtResult = const ObjectsAtDto(
            cell: cell,
            objects: [wreck],
            onObject: true,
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
          await tester.tapAt(tester.getCenter(find.byType(FlutterMap)) + by);
          await tester.pump();
          await tester.pump(const Duration(milliseconds: 500));
          await tester.pump(const Duration(milliseconds: 500));
          await reach(tester, find.text('Details'));
          await tester.ensureVisible(find.text('Details'));
          await tester.pump();
          await tester.tap(find.text('Details'));
          await tester.pump(const Duration(milliseconds: 500));
          final adjust = find.text('Adjust position');
          await reach(tester, adjust);
          await tester.ensureVisible(adjust);
          await tester.pump();
          await tester.tap(adjust);
          await tester.pump();
          for (var i = 0; i < 3; i++) {
            await tester.pump(const Duration(milliseconds: 600));
          }
        }

        testWidgets('back_closes_sheet_not_app_$name', (tester) async {
          final calls = <String>[];
          tester.binding.defaultBinaryMessenger.setMockMethodCallHandler(
            SystemChannels.platform,
            (call) async {
              calls.add(call.method);
              return null;
            },
          );
          addTearDown(
            () => tester.binding.defaultBinaryMessenger
                .setMockMethodCallHandler(SystemChannels.platform, null),
          );
          await openFromChart(tester);
          expect(find.byKey(_east), findsOneWidget);
          expect(find.byType(PolylineLayer), findsOneWidget);
          await tester.binding.handlePopRoute();
          for (var i = 0; i < 3; i++) {
            await tester.pump(const Duration(milliseconds: 600));
          }
          expect(find.byKey(_east), findsNothing);
          expect(find.byType(PolylineLayer), findsNothing);
          expect(calls, isNot(contains('SystemNavigator.pop')));
          expect(api.cm93OffsetCalls, isEmpty);
          // With nothing open, two more Backs leave the app.
          await tester.binding.handlePopRoute();
          await tester.pump();
          await tester.binding.handlePopRoute();
          await tester.pump();
          expect(calls, contains('SystemNavigator.pop'));
        });

        testWidgets('keyboard_keeps_sheet_below_safety_strips_$name', (
          tester,
        ) async {
          api.simulating.value = true;
          await openFromChart(tester, by: Offset.zero);
          // A keyboard 40% of the screen high, with a field in focus.
          tester.view.viewInsets = FakeViewPadding(bottom: view.height * 0.4);
          await tester.tap(find.byKey(_eastField));
          await tester.pump(const Duration(milliseconds: 600));
          final banner = tester.getRect(find.byType(SimulatorBanner));
          // On a narrow window the sheet is the panel over the chart.
          final sheet = tester.getRect(
            view.width < wideFromWidth
                ? find.byKey(const Key('chartPanel'))
                : find.byKey(const ValueKey('cm93Sheet')),
          );
          expect(banner.bottom, greaterThan(0));
          expect(
            sheet.top,
            greaterThanOrEqualTo(banner.bottom),
            reason: 'sheet $sheet, banner $banner',
          );
          expect(tester.takeException(), isNull);
        });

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
            onObject: true,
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
          await reach(tester, find.text('Details'));
          await tester.ensureVisible(find.text('Details'));
          await tester.pump();
          await tester.tap(find.text('Details'));
          await tester.pump(const Duration(milliseconds: 500));
          final adjust = find.text('Adjust position');
          await reach(tester, adjust);
          await tester.ensureVisible(adjust);
          await tester.pump();
          await tester.tap(adjust);
          await tester.pump();
          await tester.pump(const Duration(milliseconds: 600));
          await tester.pump(const Duration(milliseconds: 600));
          await tester.pump(const Duration(milliseconds: 600));
          // The modal objects sheet is gone; the offset sheet is up.
          expect(find.byType(ChartObjectsSheet), findsNothing);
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
