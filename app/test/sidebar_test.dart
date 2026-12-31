// SPDX-License-Identifier: GPL-3.0-or-later

// Part 3 (#116), task 3.2: on a wide window the chart has a sidebar with MOB,
// Centre and the menu; the floating buttons are gone. On a narrow window
// nothing changes.

import 'dart:async';
import 'dart:io';

import 'package:dhruva/gps/gps_off.dart';
import 'package:dhruva/app.dart';
import 'package:dhruva/downloads/get_charts_screen.dart';
import 'package:dhruva/engine/engine_api.dart';
import 'package:dhruva/layout/sidebar.dart' show sidebarFloor;
import 'package:dhruva/map/chart_screen.dart';
import 'package:dhruva/map/map_buttons.dart';
import 'package:dhruva/mob/mob_watch.dart' show mobHoldDuration;
import 'package:dhruva/settings/about_page.dart' show AboutPage;
import 'package:dhruva/settings/chart_view.dart';
import 'package:dhruva/settings/ui_prefs.dart';
import 'package:dhruva/theme.dart';
import 'package:dhruva/widgets/dhruva_page.dart';
import 'package:dhruva/widgets/dhruva_sheet.dart';
import 'package:dhruva/widgets/segments.dart';
import 'package:flutter/foundation.dart';
import 'package:flutter/services.dart';
import 'package:flutter_map/flutter_map.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';

import 'package:dhruva_fakes/fake_engine_api.dart';

import 'helpers/menu_pages.dart';

const _boat = LatLonDto(lat: 18.9, lon: 72.8);
const _watching = AnchorStateDto(
  kind: AnchorStateKind.watching,
  isAlarm: false,
  distanceM: 5,
  bearingDeg: 0,
);

class _Store implements UiPrefsStore {
  final sidebar = <bool>[];
  @override
  Future<void> saveSize(UiSize size) async {}
  @override
  Future<void> saveBearings(BearingMode mode) async {}
  @override
  Future<void> saveInstrumentsFolded(bool folded) async {}
  @override
  Future<void> saveSidebarFolded(bool folded) async => sidebar.add(folded);
  @override
  Future<void> saveChartView(ChartView view) async {}
  @override
  Future<void> saveHoldHintSeen() async {}
}

const _credit = '© OpenStreetMap contributors, © OpenSeaMap';

final _mob = find.byKey(const Key('mobButton'));
final _sidebar = find.byKey(const Key('sidebar'));

/// Time for routes and dialogs to come in, without waiting for a page's
/// spinner to end (pumpAndSettle never would).
Future<void> settleSome(WidgetTester tester) async {
  await tester.pump();
  for (var i = 0; i < 6; i++) {
    await tester.pump(const Duration(milliseconds: 100));
  }
}

/// Scrolls the sidebar menu to its end, where its "More below" cue is gone
/// and the last rows are clear to tap.
Future<void> scrollMenuToEnd(WidgetTester tester, Finder row) async {
  final position = Scrollable.of(tester.element(row)).position;
  position.jumpTo(position.maxScrollExtent);
  await settleSome(tester);
}

void main() {
  late FakeEngineApi api;

  setUp(() => api = FakeEngineApi());
  tearDown(() => api.close());

  Future<void> pump(
    WidgetTester tester, {
    Size size = const Size(1280, 800),
    UiSize ui = UiSize.comfortable,
    ColourModeDto mode = ColourModeDto.day,
    bool linux = false,
    UiPrefsStore? store,
    bool folded = false,
    ValueListenable<GpsOff?>? gpsOff,
    Key? key,
    ChartView? view,
  }) async {
    tester.view.devicePixelRatio = 1;
    tester.view.physicalSize = size;
    addTearDown(tester.view.reset);
    if (linux) {
      debugDefaultTargetPlatformOverride = TargetPlatform.linux;
      addTearDown(() => debugDefaultTargetPlatformOverride = null);
    }
    await tester.pumpWidget(
      DhruvaApp(
        key: key,
        api: api,
        initialSize: ui,
        initialMode: mode,
        uiPrefsStore: store,
        initialSidebarFolded: folded,
        gpsOff: gpsOff,
        initialChartView: view,
      ),
    );
    await tester.pump(const Duration(milliseconds: 100));
  }

  DhruvaSizes sizes(WidgetTester tester) =>
      DhruvaSizes.of(tester.element(find.byType(ChartScreen)));

  NavigatorState sidebarNav(WidgetTester tester) =>
      tester.state<NavigatorState>(find.byKey(const Key('sidebarNavigator')));

  for (final ui in [UiSize.comfortable, UiSize.compact]) {
    for (final mode in [ColourModeDto.day, ColourModeDto.night]) {
      testWidgets('menu_fades_and_covers_no_row_${ui.name}_${mode.name}', (
        tester,
      ) async {
        tester.platformDispatcher.textScaleFactorTestValue = 1.6;
        addTearDown(tester.platformDispatcher.clearTextScaleFactorTestValue);
        await pump(tester, size: const Size(900, 500), ui: ui, mode: mode);
        final fade = find.byKey(const Key('moreBelowFade'));
        expect(fade, findsOneWidget);
        expect(
          find.descendant(
            of: _sidebar,
            matching: find.byKey(const Key('moreBelowCue')),
          ),
          findsNothing,
        );
        final box = tester.widget<DecoratedBox>(fade).decoration;
        final colors =
            ((box as BoxDecoration).gradient! as LinearGradient).colors;
        expect(colors.first.a, 0);
        expect(colors.last.a, 1);
        if (mode == ColourModeDto.night) {
          for (final c in colors) {
            expect(c.r + c.g + c.b, 0);
          }
        }
        // A tap goes through it to whatever is under it.
        final hit = tester.hitTestOnBinding(tester.getCenter(fade));
        expect(
          hit.path.map((e) => e.target),
          isNot(contains(tester.renderObject(fade))),
        );
      });
    }
  }

  // Whole-window runs: both densities, and as Linux.
  for (final ui in [UiSize.comfortable, UiSize.compact]) {
    for (final linux in [false, true]) {
      final where = '${ui.name}${linux ? '_linux' : ''}';

      testWidgets('wide_has_sidebar_and_no_floating_buttons_$where', (
        tester,
      ) async {
        await pump(tester, ui: ui, linux: linux);
        expect(_sidebar, findsOneWidget);
        expect(find.byType(MapButtons), findsNothing);
        expect(find.byKey(const Key('menuButton')), findsNothing);
        expect(find.byKey(const Key('groupButton')), findsNothing);
        expect(find.byKey(const Key('mobEdit')), findsNothing);
        final s = sizes(tester);
        expect(tester.getSize(_sidebar).width, s.sidebarWidth);
        // The one MOB, full size, inside the sidebar, with Centre; the menu
        // (with the Charts row) and Fold under them.
        expect(_mob, findsOneWidget);
        expect(tester.getSize(_mob).width, s.mobButton);
        expect(tester.getSize(_mob).height, s.mobButton);
        final bar = tester.getRect(_sidebar);
        expect(bar.contains(tester.getCenter(_mob)), isTrue);
        final centre = find.byKey(const Key('centreButton'));
        expect(centre, findsOneWidget);
        expect(bar.contains(tester.getCenter(centre)), isTrue);
        expect(tester.getSize(centre).height, greaterThanOrEqualTo(s.tapFloor));
        expect(
          find.descendant(of: centre, matching: find.byType(Text)),
          findsOneWidget,
          reason: 'labelled: Centre on boat, or Centred on boat',
        );
        expect(find.byKey(const Key('menuPlace_charts')), findsOneWidget);
        expect(find.byKey(const Key('menuPlace_settings')), findsOneWidget);
        expect(find.byTooltip('Fold the menu'), findsOneWidget);
        expect(
          find.descendant(
            of: find.byKey(const Key('sidebarFold')),
            matching: find.text('Menu'),
          ),
          findsOneWidget,
        );
        expect(find.byKey(const Key('sidebarNavigator')), findsOneWidget);
        // Nothing but the sidebar at the chart's right edge: it is at the
        // window's edge, full height of the page.
        expect(bar.right, closeTo(1280, 0.01));
        expect(tester.getSize(find.byType(FlutterMap)).width, 1280 - bar.width);
        // MOB is held, and works.
        final g = await tester.startGesture(tester.getCenter(_mob));
        await tester.pump(mobHoldDuration);
        await g.up();
        await tester.pump();
        expect(api.mobCalls, ['markMob']);
      });

      // Fold is at the bottom in an ordinary small window too.
      testWidgets('fold_at_the_bottom_at_900x600_$where', (tester) async {
        await pump(tester, size: const Size(900, 600), ui: ui, linux: linux);
        final fold = tester.getRect(find.byKey(const Key('sidebarFold')));
        final menu = tester.getRect(find.byKey(const Key('sidebarNavigator')));
        expect(fold.top, greaterThanOrEqualTo(menu.bottom));
        await tester.tap(find.byKey(const Key('sidebarFold')));
        await tester.pumpAndSettle();
        expect(find.byTooltip('Open the menu'), findsOneWidget);
      });

      testWidgets('narrow_keeps_floating_buttons_$where', (tester) async {
        await pump(tester, size: const Size(800, 600), ui: ui, linux: linux);
        expect(_sidebar, findsNothing);
        expect(find.byType(MapButtons), findsOneWidget);
        expect(find.byKey(const Key('menuButton')), findsOneWidget);
        expect(find.byKey(const Key('groupButton')), findsOneWidget);
        expect(_mob, findsOneWidget);
        expect(find.byKey(const Key('sidebarFold')), findsNothing);
      });

      testWidgets('one_mob_with_dialog_open_$where', (tester) async {
        await pump(tester, ui: ui, linux: linux);
        expect(_mob.hitTestable(), findsOneWidget);
        final context = tester.element(find.byType(Scaffold).first);
        Future<void> openDialog() async {
          unawaited(
            showDialog<void>(
              context: context,
              builder: (_) => const AlertDialog(
                key: Key('someDialog'),
                title: Text('Delete route?'),
              ),
            ),
          );
          await tester.pumpAndSettle();
          expect(find.byKey(const Key('someDialog')), findsOneWidget);
        }

        await openDialog();
        expect(
          _mob.hitTestable(),
          findsOneWidget,
          reason: 'one MOB over the dialog',
        );
        // The dialog closes: the sidebar's own MOB is back, and one.
        Navigator.of(context).pop();
        await tester.pumpAndSettle();
        expect(find.byKey(const Key('someDialog')), findsNothing);
        expect(_mob.hitTestable(), findsOneWidget);
        expect(_mob.hitTestable(), findsOneWidget);
        // Over the dialog again: the hold works, and leaves the dialog be.
        await openDialog();
        final g = await tester.startGesture(
          tester.getCenter(_mob.hitTestable()),
        );
        await tester.pump(mobHoldDuration);
        await g.up();
        await tester.pump();
        expect(api.mobCalls, ['markMob']);
        expect(find.byKey(const Key('someDialog')), findsOneWidget);
      });

      // Each way something can be over the chart: exactly one reachable MOB,
      // and a hold on it raises MOB.
      for (final (scenario, place, inSidebar, sheet, dialog) in const [
        ('page_in_the_sidebar', null, true, false, false),
        ('sheet', null, false, true, false),
        ('dialog_over_a_page_in_the_sidebar', null, true, false, true),
        ('routes_in_the_sidebar', 'routes', false, false, false),
        ('settings_in_the_sidebar', 'settings', false, false, false),
        ('marks_in_the_sidebar', 'marks', false, false, false),
        ('tracks_in_the_sidebar', 'tracks', false, false, false),
        ('charts_in_the_sidebar', 'charts', false, false, false),
        ('get_charts_in_the_sidebar', 'getCharts', false, false, false),
        (
          'dialog_over_get_charts_in_the_sidebar',
          'getCharts',
          false,
          false,
          true,
        ),
        ('editing_a_route', 'newRoute', false, false, false),
        ('dialog_over_charts_in_the_sidebar', 'charts', false, false, true),
        ('dialog_over_routes_in_the_sidebar', 'routes', false, false, true),
        ('dialog_over_settings_in_the_sidebar', 'settings', false, false, true),
        ('dialog_over_marks_in_the_sidebar', 'marks', false, false, true),
        ('page_over_the_whole_window', null, false, false, false),
        ('dialog_over_a_page_over_the_window', null, false, false, true),
      ]) {
        testWidgets('one_mob_${scenario}_$where', (tester) async {
          await pump(tester, ui: ui, linux: linux);
          final context = tester.element(find.byType(Scaffold).first);
          if (place == 'newRoute') {
            // Editing a route: its bar is in the sidebar.
            await newRouteFromMenu(tester);
            expect(
              find.descendant(
                of: _sidebar,
                matching: find.byKey(const Key('doneButton')),
              ),
              findsOneWidget,
            );
          } else if (place == 'getCharts') {
            // Settings › Charts › Get charts, beside the chart.
            for (final key in [
              'menuPlace_settings',
              'settingsRow_charts',
              'getChartsButton',
            ]) {
              final f = find.byKey(Key(key));
              await tester.ensureVisible(f);
              await settleSome(tester);
              await tester.tap(f);
              await settleSome(tester);
            }
            expect(find.byType(GetChartsScreen), findsOneWidget);
            expect(
              find.descendant(
                of: _sidebar,
                matching: find.byType(GetChartsScreen),
              ),
              findsOneWidget,
            );
          } else if (place != null) {
            // These open in the sidebar, beside the chart.
            await scrollMenuToEnd(tester, find.byKey(Key('menuPlace_$place')));
            await tester.tap(find.byKey(Key('menuPlace_$place')));
            await settleSome(tester);
            expect(_sidebar, findsOneWidget);
            expect(find.byType(FlutterMap), findsOneWidget);
          } else if (scenario.contains('whole_window')) {
            // A page on the app's own Navigator, over the sidebar too.
            unawaited(
              Navigator.of(context).push(
                MaterialPageRoute<void>(
                  builder: (_) => DhruvaPage(
                    api: api,
                    title: 'A page',
                    child: const SizedBox(key: Key('placeBody')),
                  ),
                ),
              ),
            );
            await settleSome(tester);
          } else if (inSidebar) {
            unawaited(
              sidebarNav(tester).push(
                MaterialPageRoute<void>(
                  builder: (_) => DhruvaPage(
                    api: api,
                    title: 'A place',
                    child: const SizedBox(key: Key('placeBody')),
                  ),
                ),
              ),
            );
            await settleSome(tester);
            expect(find.byKey(const Key('placeBody')), findsOneWidget);
          } else if (sheet) {
            unawaited(
              showDhruvaSheet<void>(
                context: context,
                builder: (_) => const SizedBox(height: 100),
              ),
            );
            await settleSome(tester);
          }
          if (dialog) {
            unawaited(
              showDialog<void>(
                context: tester.element(find.byType(Scaffold).last),
                builder: (_) => const AlertDialog(
                  key: Key('someDialog'),
                  title: Text('Delete?'),
                ),
              ),
            );
            await settleSome(tester);
            expect(find.byKey(const Key('someDialog')), findsOneWidget);
          }
          expect(_mob.hitTestable(), findsOneWidget, reason: scenario);
          final g = await tester.startGesture(
            tester.getCenter(_mob.hitTestable()),
          );
          await tester.pump(mobHoldDuration);
          await g.up();
          await tester.pump();
          expect(api.mobCalls, ['markMob'], reason: scenario);
        });
      }

      testWidgets('folded_strip_keeps_mob_and_centre_$where', (tester) async {
        await pump(tester, ui: ui, linux: linux);
        await tester.tap(find.byKey(const Key('sidebarFold')));
        await tester.pumpAndSettle();
        final s = sizes(tester);
        expect(tester.getSize(_sidebar).width, s.sidebarFoldedWidth);
        expect(find.byKey(const Key('menuPlace_charts')), findsNothing);
        expect(find.byKey(const Key('sidebarFold')), findsNothing);
        expect(_mob.hitTestable(), findsOneWidget);
        expect(tester.getSize(_mob).width, s.mobButton);
        expect(_mob.hitTestable(), findsOneWidget);
        final centre = find.byKey(const Key('centreButton'));
        final open = find.byKey(const Key('sidebarOpen'));
        for (final f in [centre, open]) {
          expect(f, findsOneWidget);
          expect(tester.getSize(f).width, greaterThanOrEqualTo(s.tapFloor));
          expect(tester.getSize(f).height, greaterThanOrEqualTo(s.tapFloor));
          final r = tester.getRect(f);
          expect(tester.getRect(_sidebar).contains(r.topLeft), isTrue);
          expect(tester.getRect(_sidebar).contains(r.bottomRight), isTrue);
          expect(f.hitTestable(), findsOneWidget);
        }
        // Open again, and fold again: MOB still works in the strip.
        await tester.tap(open);
        await tester.pumpAndSettle();
        expect(tester.getSize(_sidebar).width, s.sidebarWidth);
        expect(find.byKey(const Key('menuPlace_charts')), findsOneWidget);
        await tester.tap(find.byKey(const Key('sidebarFold')));
        await tester.pumpAndSettle();
        final g = await tester.startGesture(tester.getCenter(_mob));
        await tester.pump(mobHoldDuration);
        await g.up();
        await tester.pump();
        expect(api.mobCalls, ['markMob']);
      });

      testWidgets('folding_keeps_the_place_that_was_open_$where', (
        tester,
      ) async {
        await pump(tester, ui: ui, linux: linux);
        unawaited(
          sidebarNav(tester).push(
            MaterialPageRoute<void>(
              builder: (_) => const Text('A place', key: Key('aPlace')),
            ),
          ),
        );
        await tester.pumpAndSettle();
        expect(find.byKey(const Key('aPlace')), findsOneWidget);
        await tester.tap(find.byKey(const Key('sidebarFold')));
        await tester.pumpAndSettle();
        expect(find.byKey(const Key('aPlace')), findsNothing);
        await tester.tap(find.byKey(const Key('sidebarOpen')));
        await tester.pumpAndSettle();
        expect(find.byKey(const Key('aPlace')), findsOneWidget);
      });

      testWidgets('sidebar_night_no_white_$where', (tester) async {
        const white = Color(0xFFFFFFFF);
        await pump(tester, ui: ui, linux: linux, mode: ColourModeDto.night);
        for (final folded in [false, true]) {
          if (folded) {
            await tester.tap(find.byKey(const Key('sidebarFold')));
            await tester.pumpAndSettle();
          }
          final inside = find.descendant(
            of: _sidebar,
            matching: find.byWidgetPredicate((_) => true),
          );
          for (final e in inside.evaluate()) {
            final w = e.widget;
            if (w is Icon) {
              expect(w.color ?? IconTheme.of(e).color, isNot(white));
            }
            if (w is Material) expect(w.color, isNot(white));
            if (w is Text) {
              final c = DefaultTextStyle.of(e).style.merge(w.style).color;
              expect(c, isNot(white), reason: 'text ${w.data}');
            }
            if (w is DecoratedBox && w.decoration is BoxDecoration) {
              expect((w.decoration as BoxDecoration).color, isNot(white));
            }
          }
        }
      });

      testWidgets('menu_in_the_sidebar_stays_live_$where', (tester) async {
        api.boat = true;
        await pump(tester, ui: ui, linux: linux);
        Segments<ColourModeDto> segments() =>
            tester.widget(find.byType(Segments<ColourModeDto>));
        expect(segments().value, ColourModeDto.day);
        // The mode changes another way (the app's own setter).
        tester
            .widget<ChartScreen>(find.byType(ChartScreen))
            .onSetMode(ColourModeDto.dusk);
        await tester.pump();
        await tester.pump(const Duration(seconds: 1));
        expect(segments().value, ColourModeDto.dusk);
        // And through the menu itself: no sheet to close, the menu stays.
        await tester.tap(find.byKey(const Key('colourChoice_night')));
        await tester.pump();
        await tester.pump(const Duration(seconds: 1));
        expect(segments().value, ColourModeDto.night);
        expect(find.byKey(const Key('menuPlace_settings')), findsOneWidget);

        // Recording: the dot comes and goes while the menu stays open.
        api.emitFix(
          const PositionFixDto(
            pos: LatLonDto(lat: 18.92, lon: 72.83),
            timeMs: 0,
            source: FixSourceDto.device,
          ),
        );
        await tester.pump(const Duration(milliseconds: 100));
        expect(find.byKey(const Key('tracksDot')), findsNothing);
        await toggleTrackFromMenu(tester);
        expect(find.byKey(const Key('tracksDot')), findsOneWidget);
        await toggleTrackFromMenu(tester);
        expect(find.byKey(const Key('tracksDot')), findsNothing);

        // Anchor: armed from elsewhere, the row follows.
        expect(find.byKey(const Key('menuPlace_anchor')), findsOneWidget);
        expect(find.text('Watch on'), findsNothing);
        api.config = const AnchorConfigDto(anchor: _boat, radiusM: 40);
        api.emitAnchor(_watching);
        await tester.pump(const Duration(milliseconds: 100));
        expect(find.text('Watch on'), findsOneWidget);
      });
    }
  }

  testWidgets('wide_sidebar_does_not_hide_the_strips_1280x800', (tester) async {
    api.boat = true;
    api.config = const AnchorConfigDto(anchor: _boat, radiusM: 40);
    api.anchor = _watching;
    api.simulating.value = true;
    final off = ValueNotifier<GpsOff?>(GpsOff.locationOff);
    addTearDown(off.dispose);
    await pump(tester, gpsOff: off);
    final bar = tester.getRect(_sidebar);
    for (final k in ['gpsOffBanner', 'anchorStrip']) {
      final f = find.byKey(Key(k));
      expect(f, findsOneWidget, reason: k);
      expect(tester.getRect(f).overlaps(bar), isFalse, reason: k);
      expect(f.hitTestable(), findsOneWidget, reason: k);
    }
    final banner = find.text('SIMULATOR — not real GPS');
    expect(banner, findsOneWidget);
    expect(tester.getRect(banner).overlaps(bar), isFalse);
    expect(banner.hitTestable(), findsOneWidget);
    expect(_mob.hitTestable(), findsOneWidget);
    // The sidebar is under the strips, not beside them: it starts below.
    expect(bar.top, greaterThan(tester.getRect(banner).bottom - 1));
  });

  // A short, wide window with the strips in a column beside the chart. The
  // column is as narrow as it can be at normal text size, and widens with
  // big text; the sidebar gives way (folds by itself, not saved) only when
  // the chart would be left under its floor. No strip ever folds.
  for (final ui in [UiSize.comfortable, UiSize.compact]) {
    for (final linux in [false, true]) {
      for (final scale in const [1.0, 2.0]) {
        testWidgets('short_wide_screen_folds_sidebar_not_strips_${ui.name}'
            '${linux ? '_linux' : ''}_x$scale', (tester) async {
          tester.platformDispatcher.textScaleFactorTestValue = scale;
          addTearDown(tester.platformDispatcher.clearAllTestValues);
          api.boat = true;
          api.config = const AnchorConfigDto(anchor: _boat, radiusM: 40);
          api.anchor = _watching;
          api.simulating.value = true;
          final off = ValueNotifier<GpsOff?>(GpsOff.locationOff);
          addTearDown(off.dispose);
          final store = _Store();
          await pump(
            tester,
            // Compact puts the strips beside the chart only under 480 tall,
            // which is narrow when fresh: it starts tall and shrinks (a wide
            // window stays wide down to 460).
            size: Size(1024, ui == UiSize.compact ? 800 : 500),
            ui: ui,
            linux: linux,
            gpsOff: off,
            store: store,
          );
          if (ui == UiSize.compact) {
            tester.view.physicalSize = const Size(1024, 470);
            await tester.pumpAndSettle();
          }
          final s = sizes(tester);
          // The strips are in a column beside the chart.
          final column = tester.getRect(find.byKey(const Key('sideStrips')));
          final bar = tester.getRect(_sidebar);
          final chart = tester.getRect(find.byType(FlutterMap));
          final fits = 1024 - column.width - s.sidebarWidth >= s.sideChartFloor;
          // Open when the chart keeps its floor, folded by itself when not
          // (never saved).
          expect(
            bar.width,
            fits ? s.sidebarWidth : s.sidebarFoldedWidth,
            reason: 'column ${column.width}',
          );
          expect(fits, scale == 1.0, reason: 'the cases cover both');
          expect(store.sidebar, isEmpty);
          expect(chart.width, greaterThanOrEqualTo(s.sideChartFloor));
          expect(chart.overlaps(bar), isFalse);
          expect(column.overlaps(bar), isFalse);
          // Every strip is there, clear of the sidebar, and wholly in the
          // column or reachable by scrolling it (with the "more below" cue
          // shown when it overflows). The cue shows a frame after layout.
          await tester.pumpAndSettle();
          await tester.pump();
          final banner = find.text('SIMULATOR — not real GPS');
          final strips = [
            find.byKey(const Key('gpsOffBanner')),
            find.byKey(const Key('anchorStrip')),
            banner,
          ];
          final colRect = tester.getRect(find.byKey(const Key('sideStrips')));
          bool whole(Finder f) {
            final r = tester.getRect(f);
            return r.top >= colRect.top - 0.5 &&
                r.bottom <= colRect.bottom + 0.5;
          }

          for (final f in strips) {
            expect(f, findsOneWidget);
            expect(tester.getRect(f).overlaps(bar), isFalse);
          }
          if (strips.every(whole)) {
            for (final f in strips) {
              expect(f.hitTestable(), findsOneWidget);
            }
          } else {
            expect(
              find.byKey(const Key('moreBelowCue')),
              findsOneWidget,
              reason: 'overflowing strips say there is more',
            );
            // Scroll the column to its end: the last strip is then whole
            // and reachable; the first one was whole at the start.
            await tester.drag(
              find.byKey(const Key('sideStrips')),
              const Offset(0, -2000),
            );
            await tester.pumpAndSettle();
            expect(whole(strips.last) || whole(strips[1]), isTrue);
            expect(strips[1].hitTestable(), findsOneWidget);
          }
          // MOB reachable, and one.
          expect(_mob.hitTestable(), findsOneWidget);
          if (!fits) {
            // Asked to open: it cannot, the chart would be squeezed.
            await tester.tap(find.byKey(const Key('sidebarOpen')));
            await tester.pumpAndSettle();
            expect(tester.getSize(_sidebar).width, s.sidebarFoldedWidth);
            expect(
              tester.getSize(find.byType(FlutterMap)).width,
              greaterThanOrEqualTo(s.sideChartFloor),
            );
          }
        });
      }
    }
  }

  // Big text with every strip up on a wide window not short enough for
  // the strips to go beside the chart: the strips take nearly all the
  // height above the chart and the sidebar. The sidebar keeps its floor
  // (the strips and instruments scroll instead): no overflow, every strip
  // there, and one whole MOB to hold. Text x3.5 makes the strips taller
  // than the window on any machine (at x2 how tall they get differs
  // between machines: CI squeezed the sidebar to nothing).
  for (final ui in [UiSize.comfortable, UiSize.compact]) {
    for (final linux in [false, true]) {
      for (final (scale, height) in const [
        (2.0, 800.0),
        (2.0, 760.0),
        (2.0, 730.0),
        (2.0, 720.0),
        (2.0, 640.0),
        (2.0, 600.0),
        (2.0, 560.0),
        (2.0, 500.0),
        (3.5, 800.0),
        (3.5, 720.0),
      ]) {
        testWidgets('tall_strips_squeeze_the_sidebar_${ui.name}'
            '${linux ? '_linux' : ''}_x${scale}_${height.toInt()}', (
          tester,
        ) async {
          tester.platformDispatcher.textScaleFactorTestValue = scale;
          addTearDown(tester.platformDispatcher.clearAllTestValues);
          api.boat = true;
          api.config = const AnchorConfigDto(anchor: _boat, radiusM: 40);
          api.anchor = _watching;
          api.simulating.value = true;
          final off = ValueNotifier<GpsOff?>(GpsOff.locationOff);
          addTearDown(off.dispose);
          await pump(
            tester,
            size: Size(1024, height),
            ui: ui,
            linux: linux,
            gpsOff: off,
          );
          for (final open in [true, false]) {
            if (!open) {
              // Short enough to fold by itself: nothing more to see.
              final fold = find.byKey(const Key('sidebarFold'));
              if (fold.evaluate().isEmpty) break;
              await tester.tap(fold);
              await tester.pumpAndSettle();
            }
            expect(tester.takeException(), isNull, reason: 'open $open');
            expect(find.text('SIMULATOR — not real GPS'), findsOneWidget);
            expect(find.byKey(const Key('gpsOffBanner')), findsOneWidget);
            expect(find.byKey(const Key('anchorStrip')), findsOneWidget);
            // The whole MOB in the sidebar, which keeps its floor.
            final bar = tester.getRect(_sidebar);
            final mob = tester.getRect(_mob);
            final why =
                'open $open: sidebar $bar, MOB $mob, window '
                '${tester.view.physicalSize}, strips '
                '${tester.getRect(find.byKey(const Key('topStrips')).evaluate().isEmpty ? find.byKey(const Key('sideStrips')) : find.byKey(const Key('topStrips')))}';
            expect(
              bar.height,
              greaterThanOrEqualTo(sidebarFloor(sizes(tester)) - 0.5),
              reason: why,
            );
            expect(
              mob.top >= bar.top - 0.5 && mob.bottom <= bar.bottom + 0.5,
              isTrue,
              reason: why,
            );
            expect(_mob.hitTestable(), findsOneWidget, reason: why);
          }
        });
      }
    }
  }

  testWidgets('fold_state_survives_restart', (tester) async {
    final store = _Store();
    await pump(tester, store: store);
    await tester.tap(find.byKey(const Key('sidebarFold')));
    await tester.pumpAndSettle();
    expect(store.sidebar, [true]);
    // A restart: a new app, started from what was saved.
    await tester.pumpWidget(const SizedBox());
    await pump(tester, store: store, folded: true, key: UniqueKey());
    final s = sizes(tester);
    expect(tester.getSize(_sidebar).width, s.sidebarFoldedWidth);
    await tester.tap(find.byKey(const Key('sidebarOpen')));
    await tester.pumpAndSettle();
    expect(store.sidebar, [true, false]);
    expect(tester.getSize(_sidebar).width, s.sidebarWidth);
  });

  test('sidebar_fold_is_kept_in_a_file', () async {
    final dir = await Directory.systemTemp.createTemp('dhruva-sidebar');
    addTearDown(() => dir.delete(recursive: true));
    expect((await FileUiPrefsStore.load(dir)).sidebarFolded, isFalse);
    final store = FileUiPrefsStore(dir);
    await store.saveSidebarFolded(true);
    expect((await FileUiPrefsStore.load(dir)).sidebarFolded, isTrue);
    await store.saveSidebarFolded(false);
    expect((await FileUiPrefsStore.load(dir)).sidebarFolded, isFalse);
    await File('${dir.path}/sidebar_folded').writeAsString('maybe');
    expect((await FileUiPrefsStore.load(dir)).sidebarFolded, isFalse);
  });

  testWidgets('esc_goes_back_then_folds', (tester) async {
    final store = _Store();
    await pump(tester, store: store);
    final focus = FocusNode();
    addTearDown(focus.dispose);
    unawaited(
      sidebarNav(tester).push(
        MaterialPageRoute<void>(
          builder: (_) => Material(
            child: TextField(
              key: const Key('aField'),
              focusNode: focus,
              autofocus: true,
            ),
          ),
        ),
      ),
    );
    await tester.pumpAndSettle();
    expect(find.byKey(const Key('aField')), findsOneWidget);
    // In a text field Esc is the field's.
    await tester.sendKeyEvent(LogicalKeyboardKey.escape);
    await tester.pumpAndSettle();
    expect(find.byKey(const Key('aField')), findsOneWidget);
    expect(store.sidebar, isEmpty);
    // Out of the field: Esc goes back one place...
    focus.unfocus();
    await tester.pump();
    await tester.sendKeyEvent(LogicalKeyboardKey.escape);
    await tester.pumpAndSettle();
    expect(find.byKey(const Key('aField')), findsNothing);
    expect(find.byKey(const Key('menuPlace_charts')), findsOneWidget);
    expect(store.sidebar, isEmpty);
    // ...and from the menu it folds the sidebar.
    await tester.sendKeyEvent(LogicalKeyboardKey.escape);
    await tester.pumpAndSettle();
    expect(store.sidebar, [true]);
    expect(find.byKey(const Key('sidebarOpen')), findsOneWidget);
    // Folded: nothing more to do.
    await tester.sendKeyEvent(LogicalKeyboardKey.escape);
    await tester.pumpAndSettle();
    expect(store.sidebar, [true]);
  });

  testWidgets('esc_leaves_a_dialog_alone', (tester) async {
    final store = _Store();
    await pump(tester, store: store);
    unawaited(
      showDialog<void>(
        context: tester.element(find.byType(Scaffold).first),
        builder: (_) => const AlertDialog(title: Text('Sure?')),
      ),
    );
    await tester.pumpAndSettle();
    await tester.sendKeyEvent(LogicalKeyboardKey.escape);
    await tester.pumpAndSettle();
    expect(find.text('Sure?'), findsNothing, reason: 'the dialog took Esc');
    expect(store.sidebar, isEmpty, reason: 'the sidebar did not fold');
  });

  testWidgets('crossing_the_cut_off_keeps_working', (tester) async {
    await pump(tester);
    expect(_sidebar, findsOneWidget);
    tester.view.physicalSize = const Size(800, 600);
    await tester.pumpAndSettle();
    expect(tester.takeException(), isNull);
    expect(_sidebar, findsNothing);
    expect(find.byType(MapButtons), findsOneWidget);
    expect(_mob.hitTestable(), findsOneWidget);
    tester.view.physicalSize = const Size(1280, 800);
    await tester.pumpAndSettle();
    expect(tester.takeException(), isNull);
    expect(_sidebar, findsOneWidget);
    expect(find.byType(MapButtons), findsNothing);
    expect(_mob.hitTestable(), findsOneWidget);
  });

  // A place open in the sidebar while the strips show: the strips stay in
  // reach, clear of the sidebar, and the chart keeps its floor.
  for (final ui in [UiSize.comfortable, UiSize.compact]) {
    for (final linux in [false, true]) {
      testWidgets('settings_in_the_sidebar_keeps_the_strips_${ui.name}'
          '${linux ? '_linux' : ''}', (tester) async {
        api.boat = true;
        api.config = const AnchorConfigDto(anchor: _boat, radiusM: 40);
        api.anchor = _watching;
        api.simulating.value = true;
        final off = ValueNotifier<GpsOff?>(GpsOff.locationOff);
        addTearDown(off.dispose);
        await pump(tester, ui: ui, linux: linux, gpsOff: off);
        await scrollMenuToEnd(
          tester,
          find.byKey(const Key('menuPlace_settings')),
        );
        await tester.tap(find.byKey(const Key('menuPlace_settings')));
        await settleSome(tester);
        expect(find.byKey(const Key('settingsPage')), findsOneWidget);
        final bar = tester.getRect(_sidebar);
        for (final k in ['gpsOffBanner', 'anchorStrip']) {
          final f = find.byKey(Key(k));
          expect(f, findsOneWidget, reason: k);
          expect(tester.getRect(f).overlaps(bar), isFalse, reason: k);
          expect(f.hitTestable(), findsOneWidget, reason: k);
        }
        final banner = find.text('SIMULATOR — not real GPS');
        expect(banner, findsOneWidget);
        expect(tester.getRect(banner).overlaps(bar), isFalse);
        expect(banner.hitTestable(), findsOneWidget);
        expect(_mob.hitTestable(), findsOneWidget);
        final chart = tester.getRect(find.byType(FlutterMap));
        expect(chart.width, greaterThanOrEqualTo(sizes(tester).sideChartFloor));
      });
    }
  }

  testWidgets('menu_place_charts_opens_the_charts_sheet', (tester) async {
    await pump(tester);
    await tester.tap(find.byKey(const Key('menuPlace_charts')));
    await tester.pumpAndSettle();
    expect(tester.takeException(), isNull);
    // The Charts sheet opens in the sidebar (task 3.3), under a ‹.
    expect(find.byType(BottomSheet), findsNothing);
    expect(
      find.descendant(
        of: _sidebar,
        matching: find.byKey(const Key('backButton')),
      ),
      findsOneWidget,
    );
  });

  testWidgets('centre_button_in_the_sidebar_follows_the_boat', (tester) async {
    await pump(tester);
    api.emitFix(
      const PositionFixDto(
        pos: _boat,
        sogKn: 5,
        cogDeg: 90,
        accuracyM: 5,
        timeMs: 1766000000000,
        source: FixSourceDto.device,
      ),
    );
    await tester.pump(const Duration(milliseconds: 100));
    // The chart follows the boat from the start; a hand on the chart ends it.
    await tester.drag(find.byType(FlutterMap), const Offset(200, 100));
    await tester.pump(const Duration(milliseconds: 500));
    expect(find.text('Centre on boat'), findsOneWidget);
    await tester.tap(find.byKey(const Key('centreButton')));
    await tester.pump(const Duration(milliseconds: 500));
    expect(find.text('Centred on boat'), findsOneWidget);
  });

  // Narrow: the same empty pages, and a new route can be started.
  for (final ui in [UiSize.comfortable, UiSize.compact]) {
    for (final linux in [false, true]) {
      testWidgets('empty_tracks_and_routes_say_so_narrow_${ui.name}'
          '${linux ? '_linux' : ''}', (tester) async {
        await pump(tester, size: const Size(700, 900), ui: ui, linux: linux);
        for (final (place, text) in [
          ('tracks', 'No tracks yet'),
          ('routes', 'No routes yet'),
        ]) {
          await tester.tap(find.byKey(const Key('menuButton')));
          await settleSome(tester);
          await tester.tap(find.byKey(Key('menuPlace_$place')));
          await settleSome(tester);
          expect(find.text(text), findsOneWidget);
          if (place == 'routes') {
            final fresh = find.byKey(const Key('newRouteButton'));
            expect(fresh.hitTestable(), findsOneWidget);
            await tester.tap(fresh);
            await settleSome(tester);
            expect(find.byKey(const Key('editRouteName')), findsNothing);
            expect(find.byKey(const Key('doneButton')), findsOneWidget);
          } else {
            await tester.tap(find.byKey(const Key('backButton')));
            await settleSome(tester);
          }
        }
      });
    }
  }

  // On a short window the sidebar's Fold is an icon: still a full tap
  // target, and it folds; MOB and Centre keep their full size.
  for (final ui in [UiSize.comfortable, UiSize.compact]) {
    for (final linux in [false, true]) {
      testWidgets('short_sidebar_fold_is_tappable_${ui.name}'
          '${linux ? '_linux' : ''}', (tester) async {
        final store = _Store();
        await pump(
          tester,
          size: const Size(1024, 500),
          ui: ui,
          linux: linux,
          store: store,
        );
        final s = sizes(tester);
        final fold = find.byKey(const Key('sidebarFold'));
        expect(fold, findsOneWidget);
        final size = tester.getSize(fold);
        expect(size.width, greaterThanOrEqualTo(s.tapFloor));
        expect(size.height, greaterThanOrEqualTo(s.tapFloor));
        expect(tester.getSize(_mob).width, s.mobButton);
        expect(tester.getSize(_mob).height, s.mobButton);
        final centre = tester.getSize(find.byKey(const Key('centreButton')));
        expect(centre.height, greaterThanOrEqualTo(s.tapFloor));
        expect(fold.hitTestable(), findsOneWidget);
        await tester.tap(fold);
        await settleSome(tester);
        expect(tester.getSize(_sidebar).width, s.sidebarFoldedWidth);
        expect(store.sidebar, [true]);
      });
    }
  }

  // A place in the sidebar is reachable by a finger: every control either
  // shows or comes into reach by dragging the content, never under the
  // footer or the MOB row. Drags only; no ensureVisible.
  for (final size in const [Size(1280, 800), Size(1024, 500)]) {
    for (final ui in [UiSize.comfortable, UiSize.compact]) {
      for (final linux in [false, true]) {
        final where =
            '${size.width.round()}x${size.height.round()}_${ui.name}'
            '${linux ? '_linux' : ''}';

        /// Drags the sidebar's content up, as a finger would, until [f]
        /// can be tapped; fails if it never can.
        Future<void> dragTo(WidgetTester tester, Finder f) async {
          final nav = tester.getRect(find.byKey(const Key('sidebarNavigator')));
          bool inReach() =>
              tester.any(f.hitTestable()) &&
              tester.getRect(f).top >= nav.top - 0.5 &&
              tester.getRect(f).bottom <= nav.bottom + 0.5;
          for (var i = 0; i < 40 && !inReach(); i++) {
            await tester.dragFrom(
              Offset(nav.center.dx, nav.center.dy),
              const Offset(0, -80),
            );
            await settleSome(tester);
          }
          expect(inReach(), isTrue, reason: '$f out of reach');
        }

        /// Drags to the very end of the content.
        Future<void> dragToEnd(WidgetTester tester) async {
          final nav = tester.getRect(find.byKey(const Key('sidebarNavigator')));
          for (var i = 0; i < 12; i++) {
            await tester.dragFrom(
              Offset(nav.center.dx, nav.center.dy),
              const Offset(0, -300),
            );
            await settleSome(tester);
          }
        }

        Future<void> openFromMenu(WidgetTester tester, Key key) async {
          await dragTo(tester, find.byKey(key));
          await tester.tap(find.byKey(key));
          await settleSome(tester);
          // ‹ is in reach on every opened place.
          final back = find.byKey(const Key('backButton'));
          if (tester.any(back)) expect(back.hitTestable(), findsOneWidget);
        }

        void clearOfFooter(WidgetTester tester, Finder f) {
          final nav = tester.getRect(find.byKey(const Key('sidebarNavigator')));
          final r = tester.getRect(f);
          expect(r.bottom, lessThanOrEqualTo(nav.bottom + 0.5));
          expect(r.top, greaterThanOrEqualTo(nav.top - 0.5));
        }

        testWidgets('anchor_drop_button_reachable_by_drag_$where', (
          tester,
        ) async {
          api.boat = true;
          api.fix = PositionFixDto(
            pos: _boat,
            sogKn: 0,
            accuracyM: 5,
            timeMs: 1766000000000,
            source: FixSourceDto.device,
          );
          await pump(tester, size: size, ui: ui, linux: linux);
          await openFromMenu(tester, const Key('menuPlace_anchor'));
          expect(find.text('Anchor'), findsWidgets);
          await dragTo(tester, find.byKey(const Key('dropAnchorButton')));
          clearOfFooter(tester, find.byKey(const Key('dropAnchorButton')));
          await tester.tap(find.byKey(const Key('dropAnchorButton')));
          await settleSome(tester);
          expect(api.arms, hasLength(1));
        });

        /// A pack with a credit is installed and in view: the credit takes
        /// the foot of the sidebar.
        void withCredit() {
          api.installed = const [
            InstalledPackDto(
              folder: '/c/OpenSeaMap Baltic',
              sourceId: 'osm-kap',
              packId: 'p',
              attribution: _credit,
              licence: 'CC BY-SA 2.0',
            ),
          ];
          api.chartList = const [
            ChartInfoDto(
              path: '/c/OpenSeaMap Baltic/a.kap',
              name: 'a',
              kind: ChartKindDto.bsb,
              south: 18.5,
              west: 72.5,
              north: 19.5,
              east: 73.5,
              scale: 50000,
            ),
          ];
        }

        testWidgets('empty_tracks_and_routes_say_so_in_the_sidebar_$where', (
          tester,
        ) async {
          await pump(tester, size: size, ui: ui, linux: linux);
          await openFromMenu(tester, const Key('menuPlace_tracks'));
          expect(find.text('No tracks yet'), findsOneWidget);
          await tester.tap(find.byKey(const Key('backButton')));
          await settleSome(tester);
          await openFromMenu(tester, const Key('menuPlace_routes'));
          expect(find.text('No routes yet'), findsOneWidget);
          final fresh = find.byKey(const Key('newRouteButton'));
          expect(fresh.hitTestable(), findsOneWidget);
          clearOfFooter(tester, fresh);
          await tester.tap(fresh);
          await settleSome(tester);
          expect(find.byKey(const Key('editRouteName')), findsOneWidget);
        });

        testWidgets('settings_reachable_by_drag_with_a_credit_$where', (
          tester,
        ) async {
          withCredit();
          await pump(
            tester,
            size: size,
            ui: ui,
            linux: linux,
            view: const ChartView(18.92, 72.83, 9),
          );
          expect(find.byKey(const Key('creditLine')), findsOneWidget);
          await openFromMenu(tester, const Key('menuPlace_settings'));
          await dragTo(tester, find.byKey(const Key('settingsRow_about')));
          clearOfFooter(tester, find.byKey(const Key('settingsRow_about')));
          await tester.tap(find.byKey(const Key('settingsRow_about')));
          await settleSome(tester);
          expect(find.byType(AboutPage), findsOneWidget);
        });

        testWidgets('anchor_drop_reachable_by_drag_with_a_credit_$where', (
          tester,
        ) async {
          withCredit();
          api.boat = true;
          api.fix = PositionFixDto(
            pos: _boat,
            sogKn: 0,
            accuracyM: 5,
            timeMs: 1766000000000,
            source: FixSourceDto.device,
          );
          await pump(
            tester,
            size: size,
            ui: ui,
            linux: linux,
            view: const ChartView(18.92, 72.83, 9),
          );
          expect(find.byKey(const Key('creditLine')), findsOneWidget);
          await openFromMenu(tester, const Key('menuPlace_anchor'));
          await dragTo(tester, find.byKey(const Key('dropAnchorButton')));
          clearOfFooter(tester, find.byKey(const Key('dropAnchorButton')));
          await tester.tap(find.byKey(const Key('dropAnchorButton')));
          await settleSome(tester);
          expect(api.arms, hasLength(1));
        });

        testWidgets('menu_reaches_settings_and_cue_is_gone_at_the_end_$where', (
          tester,
        ) async {
          await pump(tester, size: size, ui: ui, linux: linux);
          await dragToEnd(tester);
          final row = find.byKey(const Key('menuPlace_settings'));
          expect(row.hitTestable(), findsOneWidget);
          clearOfFooter(tester, row);
          expect(find.byKey(const Key('moreBelowCue')), findsNothing);
          await tester.tap(row);
          await settleSome(tester);
          expect(find.byKey(const Key('settingsPage')), findsOneWidget);
          expect(
            find.byKey(const Key('backButton')).hitTestable(),
            findsOneWidget,
          );
        });

        testWidgets('settings_last_row_opens_about_$where', (tester) async {
          await pump(tester, size: size, ui: ui, linux: linux);
          await openFromMenu(tester, const Key('menuPlace_settings'));
          await dragTo(tester, find.byKey(const Key('settingsRow_about')));
          clearOfFooter(tester, find.byKey(const Key('settingsRow_about')));
          await tester.tap(find.byKey(const Key('settingsRow_about')));
          await settleSome(tester);
          expect(find.byType(AboutPage), findsOneWidget);
          expect(find.byKey(const Key('settingsRow_about')), findsNothing);
        });

        testWidgets('routes_last_row_opens_after_a_scrolled_menu_$where', (
          tester,
        ) async {
          for (var i = 0; i < 12; i++) {
            api.routes['r$i'] = RouteDto(
              id: 'r$i',
              name: 'Route $i',
              points: const [],
            );
          }
          await pump(tester, size: size, ui: ui, linux: linux);
          // The menu is scrolled when Routes opens; the page starts clean.
          await openFromMenu(tester, const Key('menuPlace_routes'));
          final back = find.byKey(const Key('backButton'));
          expect(back.hitTestable(), findsOneWidget);
          expect(
            find.byKey(const Key('newRouteButton')).hitTestable(),
            findsOneWidget,
          );
          final last = find.byKey(const Key('routeRow_r11'));
          await dragTo(tester, last);
          clearOfFooter(tester, last);
          await tester.tap(last);
          await settleSome(tester);
          expect(
            find.byKey(const Key('edit_r11')),
            findsOneWidget,
            reason: 'the route opened',
          );
        });
      }
    }
  }
}
