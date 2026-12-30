// SPDX-License-Identifier: GPL-3.0-or-later

// Small fixes to sheets (first start design §4): the title beside MOB, the
// menu's actions in one row, a mark's distance from the boat, Undo after
// holding the chart, the empty Marks page, and the chart moving so the
// tapped spot stays seen. In both UI sizes.

import 'dart:io';

import 'package:dhruva/app.dart';
import 'package:dhruva/engine/engine_api.dart';
import 'package:dhruva/settings/ui_prefs.dart';
import 'package:dhruva/theme.dart';
import 'package:dhruva/tides/tide_panel.dart';
import 'package:dhruva/tides/tide_prefs.dart';
import 'package:flutter/foundation.dart';
import 'package:flutter/rendering.dart';
import 'package:flutter/services.dart';
import 'package:flutter_map/flutter_map.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:latlong2/latlong.dart';
import 'package:material_ui/material_ui.dart';

import 'package:dhruva_fakes/fake_engine_api.dart';

const _boat = LatLonDto(lat: 18.92, lon: 72.83);

PositionFixDto _fix([LatLonDto at = _boat]) =>
    PositionFixDto(pos: at, timeMs: 0, source: FixSourceDto.device);

const _longName =
    'The anchorage behind the long sandy spit below the old lighthouse, '
    'where the holding is good';

/// The real font: the test one is a square per letter, twice as wide.
Future<void> loadRoboto() async {
  final root = Platform.environment['FLUTTER_ROOT'];
  if (root == null) return;
  final loader = FontLoader('Roboto');
  for (final name in ['Regular', 'Medium', 'Bold']) {
    final file = File(
      '$root/bin/cache/artifacts/material_fonts/Roboto-$name.ttf',
    );
    loader.addFont(file.readAsBytes().then((b) => ByteData.view(b.buffer)));
  }
  await loader.load();
}

void main() {
  setUpAll(loadRoboto);

  late FakeEngineApi api;
  late MapController map;

  setUp(() {
    api = FakeEngineApi();
    map = MapController();
  });
  tearDown(() {
    map.dispose();
    api.close();
  });

  Future<void> pumpApp(
    WidgetTester tester,
    UiSize size, {
    Size view = const Size(412, 820),
    double textScale = 1,
    TidePrefsController? tidePrefs,
  }) async {
    tester.view.physicalSize = view;
    tester.view.devicePixelRatio = 1;
    tester.platformDispatcher.textScaleFactorTestValue = textScale;
    addTearDown(tester.view.reset);
    addTearDown(tester.platformDispatcher.clearTextScaleFactorTestValue);
    await tester.pumpWidget(
      DhruvaApp(
        api: api,
        mapController: map,
        initialSize: size,
        tidePrefs: tidePrefs,
      ),
    );
    await tester.pump(const Duration(milliseconds: 100));
  }

  Future<void> openMenu(WidgetTester tester) async {
    await tester.tap(find.byKey(const Key('menuButton')));
    await tester.pumpAndSettle();
  }

  /// A mark, drawn at the middle of the view moved [down] pixels.
  Future<void> addMark(
    WidgetTester tester, {
    String name = 'Mark 1',
    double down = 0,
    LatLonDto at = _boat,
  }) async {
    api.waypoints.add(WaypointDto(id: 'm1', name: name, pos: at));
    api.emit(const EngineEventDto(kind: EngineEventKind.dataChanged));
    map.move(LatLng(at.lat, at.lon), 14);
    await tester.pump();
    if (down != 0) {
      final camera = map.camera;
      map.move(
        camera.screenOffsetToLatLng(
          camera.nonRotatedSize.center(Offset(0, -down)),
        ),
        camera.zoom,
      );
    }
    await tester.pump(const Duration(milliseconds: 400));
    await tester.pump(const Duration(milliseconds: 100));
  }

  /// Tap its symbol: on a very short chart a button covers the name.
  Future<void> tapMark(WidgetTester tester) async {
    await tester.tap(
      find.descendant(
        of: find.byKey(const Key('mark_m1')),
        matching: find.byType(Icon),
      ),
    );
    await tester.pumpAndSettle();
  }

  /// Runs [pumps] without the overflows very large text brings to the
  /// instrument strip and to a mark's name on the chart, which these tests
  /// are not about. Every other error is reported as ever.
  Future<void> largeText(Future<void> Function() pumps) async {
    final report = FlutterError.onError;
    FlutterError.onError = (d) {
      if (!RegExp(r'instrument_strip\.dart|overlays\.dart').hasMatch('$d')) {
        report?.call(d);
      }
    };
    try {
      await pumps();
    } finally {
      FlutterError.onError = report;
    }
  }

  Finder title() => find.byKey(const Key('sheetTitle'));
  final mob = find.byKey(const Key('mobButton')).hitTestable();

  for (final size in [UiSize.comfortable, UiSize.compact]) {
    final density = size == UiSize.compact
        ? UiDensity.compact
        : UiDensity.comfortable;
    final sizes = DhruvaSizes.forDensity(density);
    final n = size.name;

    void expectTitleBesideMob(WidgetTester tester, String text) {
      expect(tester.widget<Text>(title()).data, text);
      final t = tester.getRect(title()), m = tester.getRect(mob);
      expect(t.center.dy, inInclusiveRange(m.top, m.bottom), reason: 'one row');
      expect(t.right, lessThanOrEqualTo(m.left));
      expect(m.size, Size.square(sizes.mobButton));
    }

    testWidgets('menu_title_shares_the_row_with_mob_$n', (tester) async {
      await pumpApp(tester, size);
      await openMenu(tester);
      expectTitleBesideMob(tester, 'Menu');
      expect(tester.takeException(), isNull);
    });

    testWidgets('chart_sheet_has_a_title_$n', (tester) async {
      await pumpApp(tester, size);
      await tester.tap(find.byKey(const Key('groupButton')));
      await tester.pumpAndSettle();
      expectTitleBesideMob(tester, 'Charts');
    });

    testWidgets('mark_sheet_title_is_its_name_once_$n', (tester) async {
      await pumpApp(tester, size);
      await addMark(tester);
      await tapMark(tester);
      expectTitleBesideMob(tester, 'Mark 1');
      expect(
        find.descendant(
          of: find.byType(BottomSheet),
          matching: find.text('Mark 1'),
        ),
        findsOneWidget,
      );
    });

    testWidgets('position_sheet_has_a_title_$n', (tester) async {
      await pumpApp(tester, size);
      api.emitFix(_fix());
      await tester.pump(const Duration(milliseconds: 100));
      await tester.tap(find.byKey(const Key('positionCell')));
      await tester.pumpAndSettle();
      expectTitleBesideMob(tester, 'Position');
    });

    for (final (where, view) in [
      ('portrait', const Size(360, 640)),
      ('landscape', const Size(640, 360)),
    ]) {
      testWidgets('long_title_large_text_still_fits_${n}_$where', (
        tester,
      ) async {
        await largeText(() async {
          await pumpApp(tester, size, view: view, textScale: 3);
          await addMark(tester, name: _longName);
          await tapMark(tester);
        });
        final text = tester.widget<Text>(title());
        // One line on a short screen, to leave the content room.
        expect(text.maxLines, where == 'landscape' ? 1 : 2);
        expect(text.overflow, TextOverflow.ellipsis);
        final m = tester.getRect(mob);
        expect(m.size, Size.square(sizes.mobButton));
        final before = tester.getRect(title());
        // The content scrolls; the title and MOB stay where they are.
        await largeText(() async {
          await tester.drag(
            find.byKey(const Key('markAway')),
            const Offset(0, -60),
          );
          await tester.pumpAndSettle();
        });
        expect(tester.getRect(title()), before);
        expect(tester.getRect(mob), m);
        await largeText(() async {
          await tester.scrollUntilVisible(
            find.byKey(const Key('markDelete')),
            40,
            scrollable: find.descendant(
              of: find.byType(BottomSheet),
              matching: find.byType(Scrollable),
            ),
          );
          await tester.ensureVisible(find.byKey(const Key('markDelete')));
          await tester.pumpAndSettle();
        });
        expect(
          find.byKey(const Key('markDelete')).hitTestable(),
          findsOneWidget,
        );
        expect(tester.takeException(), isNull);
      });
    }

    testWidgets('sidebar_sheet_title_is_beside_back_$n', (tester) async {
      await pumpApp(tester, size, view: const Size(1366, 768));
      await addMark(tester);
      await tapMark(tester);
      final t = tester.getRect(title());
      final back = tester.getRect(find.byKey(const Key('backButton')));
      expect(t.center.dy, inInclusiveRange(back.top, back.bottom));
      expect(t.left, greaterThanOrEqualTo(back.right));
    });

    // The menu's actions.
    const actions = ['menuMarkHere', 'menuTrack', 'menuNewRoute'];
    List<Rect> actionRects(WidgetTester tester) => [
      for (final k in actions) tester.getRect(find.byKey(Key(k))),
    ];

    /// No label is broken inside a word, cut, or shrunk.
    void expectWholeLabels(WidgetTester tester) {
      for (final k in actions) {
        final p = tester.renderObject<RenderParagraph>(
          find
              .descendant(
                of: find.byKey(Key(k)),
                matching: find.byType(RichText),
              )
              .last,
        );
        expect(p.didExceedMaxLines, isFalse, reason: k);
        expect(
          p.getMinIntrinsicWidth(double.infinity),
          lessThanOrEqualTo(p.size.width + 0.5),
          reason: k,
        );
        expect(
          find.descendant(
            of: find.byKey(Key(k)),
            matching: find.byType(FittedBox),
          ),
          findsNothing,
        );
      }
    }

    for (final width in [320.0, 360.0, 412.0]) {
      testWidgets('menu_actions_are_one_row_${n}_${width.toInt()}', (
        tester,
      ) async {
        // A phone: it runs no anchor watch.
        api.anchorAllowedHere = false;
        await pumpApp(tester, size, view: Size(width, 820));
        api.emitFix(_fix());
        await openMenu(tester);
        final r = actionRects(tester);
        expect(r.map((x) => x.top).toSet(), hasLength(1));
        expect(r.map((x) => x.height).toSet(), hasLength(1));
        for (final x in r) {
          expect(x.height, greaterThanOrEqualTo(sizes.tapFloor));
          expect(x.width, greaterThanOrEqualTo(sizes.tapFloor));
        }
        expectWholeLabels(tester);
        expect(tester.takeException(), isNull);
      });
    }

    testWidgets('menu_actions_wrap_for_large_text_$n', (tester) async {
      api.anchorAllowedHere = false;
      await largeText(() async {
        await pumpApp(tester, size, view: const Size(320, 700), textScale: 3);
        api.emitFix(_fix());
        await openMenu(tester);
      });
      final r = actionRects(tester);
      expect(r.map((x) => x.top).toSet().length, greaterThan(1));
      expectWholeLabels(tester);
      expect(tester.takeException(), isNull);
    });

    testWidgets('menu_reason_stays_under_the_row_$n', (tester) async {
      await pumpApp(tester, size);
      await openMenu(tester);
      final why = find.text('Mark here and Start track need GPS.');
      expect(
        tester.getRect(why).top,
        greaterThanOrEqualTo(actionRects(tester).first.bottom),
      );
    });

    // A mark's distance and bearing.
    testWidgets('mark_sheet_gives_distance_and_bearing_$n', (tester) async {
      api.magVar = 2.5;
      await pumpApp(tester, size);
      api.emitFix(_fix(const LatLonDto(lat: 18.91, lon: 72.83)));
      await addMark(tester);
      await tapMark(tester);
      expect(find.text('0.60 nm, 000°T from the boat'), findsOneWidget);
      expect(find.textContaining('Var '), findsNothing);
      // The boat moves with the sheet open.
      api.emitFix(_fix(const LatLonDto(lat: 18.90, lon: 72.83)));
      await tester.pumpAndSettle();
      expect(find.text('1.20 nm, 000°T from the boat'), findsOneWidget);
      // The position grows old: it is not measured from.
      api.emitPositionOld();
      await tester.pumpAndSettle();
      expect(find.text('Distance needs GPS'), findsOneWidget);
      expect(find.textContaining('from the boat'), findsNothing);
    });

    testWidgets('mark_sheet_without_position_says_so_$n', (tester) async {
      await pumpApp(tester, size);
      await addMark(tester);
      await tapMark(tester);
      expect(find.text('Distance needs GPS'), findsOneWidget);
    });

    testWidgets('holding_the_chart_drops_a_mark_with_undo_$n', (tester) async {
      await pumpApp(tester, size);
      await tester.longPressAt(tester.getCenter(find.byType(FlutterMap)));
      await tester.pumpAndSettle();
      await tester.tap(find.byKey(const Key('placeAddMark')));
      await tester.pumpAndSettle();
      final id = api.savedWaypoints.single.id;
      expect(find.text('Mark 1 dropped'), findsOneWidget);
      await tester.tap(find.byKey(const Key('messageAction')));
      await tester.pumpAndSettle();
      expect(api.deletedWaypoints, [id]);
    });

    for (final (platform, how) in [
      (TargetPlatform.android, 'Press and hold the chart to add one.'),
      (TargetPlatform.linux, 'Right click the chart to add one.'),
    ]) {
      testWidgets('empty_marks_page_says_how_to_add_one_${platform.name}_$n', (
        tester,
      ) async {
        debugDefaultTargetPlatformOverride = platform;
        try {
          await pumpApp(tester, size);
          await openMenu(tester);
          await tester.tap(find.byKey(const Key('menuPlace_marks')));
          await tester.pumpAndSettle();
          expect(find.text('No marks yet'), findsOneWidget);
          expect(find.text(how), findsOneWidget);
          await tester.enterText(find.byKey(const Key('marksSearch')), 'x');
          await tester.pumpAndSettle(const Duration(milliseconds: 400));
          expect(find.text('No marks found'), findsOneWidget);
          expect(find.text(how), findsNothing);
          expect(tester.takeException(), isNull);
        } finally {
          debugDefaultTargetPlatformOverride = null;
        }
      });
    }

    // The chart moves so a spot under a sheet stays seen.
    testWidgets('mark_under_the_sheet_moves_up_$n', (tester) async {
      await pumpApp(tester, size);
      await addMark(tester, down: 200);
      await tapMark(tester);
      final mark = tester.getRect(find.byKey(const Key('mark_m1')));
      final sheet = tester.getRect(find.byType(BottomSheet));
      expect(mark.center.dy + sizes.tapFloor / 2, lessThanOrEqualTo(sheet.top));
      expect(find.byKey(const Key('tapMarker')), findsNothing);
    });

    testWidgets('mark_in_view_stays_put_$n', (tester) async {
      await pumpApp(tester, size);
      await addMark(tester, down: -150);
      final centre = map.camera.center;
      await tapMark(tester);
      expect(map.camera.center, centre);
    });

    testWidgets('following_comes_back_after_the_mark_sheet_$n', (tester) async {
      await pumpApp(tester, size);
      api.emitFix(_fix());
      await tester.pumpAndSettle();
      // South of the boat, under where the sheet will be.
      await addMark(tester, at: const LatLonDto(lat: 18.902, lon: 72.83));
      map.move(toLatLngOf(_boat), 14);
      await tester.pump(const Duration(milliseconds: 500));
      expect(find.byTooltip('Centred on boat'), findsOneWidget);
      await tapMark(tester);
      expect(find.byTooltip('Centred on boat'), findsNothing);
      await tester.tapAt(const Offset(10, 100));
      await tester.pumpAndSettle();
      expect(find.byTooltip('Centred on boat'), findsOneWidget);
    });

    testWidgets('station_under_the_tide_sheet_moves_up_$n', (tester) async {
      api.tideStates = [_station];
      await pumpApp(tester, size);
      map.move(const LatLng(18.9, 72.8), 12);
      await tester.pump();
      final camera = map.camera;
      map.move(
        camera.screenOffsetToLatLng(
          camera.nonRotatedSize.center(const Offset(0, -200)),
        ),
        12,
      );
      await tester.pumpAndSettle(const Duration(milliseconds: 600));
      final marker = find.byKey(const Key('tide_s1'));
      final before = map.camera.center;
      await tester.tap(marker);
      await tester.pumpAndSettle();
      if (size == UiSize.compact) {
        // A panel beside the chart, not a sheet over it.
        expect(find.byType(TidePanel), findsOneWidget);
        expect(map.camera.center, before);
        return;
      }
      final sheet = tester.getRect(find.byType(BottomSheet));
      expect(tester.getRect(marker).bottom, lessThanOrEqualTo(sheet.top));
    });
  }
}

LatLng toLatLngOf(LatLonDto p) => LatLng(p.lat, p.lon);

const _station = TideStationStateDto(
  info: TideStationInfoDto(
    id: 's1',
    name: 'Test Harbour',
    kind: TideStationKindDto.tide,
    isReference: true,
    lat: 18.9,
    lon: 72.8,
    zone: 'UTC',
    zoneKnown: true,
    sourceName: 'x.tcd',
    dataSource: 'XTide',
  ),
  value: 1,
  rising: true,
  levelFraction: 0.5,
  slack: false,
);
