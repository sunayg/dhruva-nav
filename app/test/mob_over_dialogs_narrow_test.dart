// SPDX-License-Identifier: GPL-3.0-or-later

// Task 3.8 (#127): on a narrow window, while a dialog, a modal sheet without
// its own MOB or a pop-up menu is open over the chart or a full page, exactly
// one MOB button is visible and hit-testable, full size, and a hold on it
// starts MOB. Never zero, never two, in any frame.

import 'dart:async';

import 'package:dhruva/gps/gps_off.dart';
import 'package:dhruva/app.dart';
import 'package:dhruva/engine/engine_api.dart';
import 'package:dhruva/mob/mob_watch.dart' show mobHoldDuration;
import 'package:dhruva/settings/ui_prefs.dart';
import 'package:dhruva/theme.dart';
import 'package:dhruva/widgets/dhruva_sheet.dart';
import 'package:flutter/foundation.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';

import 'package:dhruva_fakes/fake_engine_api.dart';

const _boat = LatLonDto(lat: 18.9, lon: 72.8);
const _watching = AnchorStateDto(
  kind: AnchorStateKind.watching,
  isAlarm: false,
  distanceM: 5,
  bearingDeg: 0,
);

final _mob = find.byKey(const Key('mobButton'));

/// The two sheets over the chart with a MOB of their own: the panel over the
/// live chart, and a modal sheet (the Menu's kind).
const _kinds = [('', false), ('modal_', true)];

Finder _sheet(bool modal) =>
    modal ? find.byType(BottomSheet) : find.byKey(const Key('chartPanel'));

const _sizes = [Size(360, 640), Size(640, 360), Size(800, 600)];

Future<void> settleSome(WidgetTester tester) async {
  await tester.pump();
  for (var i = 0; i < 6; i++) {
    await tester.pump(const Duration(milliseconds: 100));
  }
}

void main() {
  late FakeEngineApi api;

  setUp(() => api = FakeEngineApi());
  tearDown(() => api.close());

  Future<void> pump(
    WidgetTester tester, {
    required Size size,
    required UiSize ui,
    required bool linux,
    ColourModeDto mode = ColourModeDto.day,
    ValueListenable<GpsOff?>? gpsOff,
  }) async {
    tester.view.devicePixelRatio = 1;
    tester.view.physicalSize = size;
    addTearDown(tester.view.reset);
    if (linux) {
      debugDefaultTargetPlatformOverride = TargetPlatform.linux;
      addTearDown(() => debugDefaultTargetPlatformOverride = null);
    }
    await tester.pumpWidget(
      DhruvaApp(api: api, initialSize: ui, initialMode: mode, gpsOff: gpsOff),
    );
    await tester.pump(const Duration(milliseconds: 100));
  }

  BuildContext chartContext(WidgetTester tester) =>
      tester.element(find.byType(Scaffold).first);

  void openConfirm(BuildContext context) => unawaited(
    showDialog<void>(
      context: context,
      builder: (_) =>
          const AlertDialog(key: Key('someDialog'), title: Text('Delete?')),
    ),
  );

  /// One hit-testable MOB, full size; a hold marks MOB.
  Future<void> oneMobThatWorks(WidgetTester tester, String why) async {
    expect(_mob.hitTestable(), findsOneWidget, reason: why);
    final sizes = DhruvaSizes.of(tester.element(find.byType(Scaffold).first));
    expect(
      tester.getSize(_mob.hitTestable()),
      Size.square(sizes.mobButton),
      reason: '$why: full size',
    );
    final g = await tester.startGesture(tester.getCenter(_mob.hitTestable()));
    await tester.pump(mobHoldDuration);
    await g.up();
    await tester.pump();
    expect(api.mobCalls, ['markMob'], reason: why);
  }

  /// The menu's row [place] (it may need a scroll), over the chart.
  Future<void> openPlace(WidgetTester tester, String place) async {
    await tester.tap(find.byKey(const Key('menuButton')));
    await settleSome(tester);
    final row = find.byKey(Key('menuPlace_$place'));
    await tester.ensureVisible(row);
    await settleSome(tester);
    await tester.tap(row);
    await settleSome(tester);
  }

  for (final ui in [UiSize.comfortable, UiSize.compact]) {
    for (final linux in [false, true]) {
      for (final size in _sizes) {
        final where =
            '${ui.name}${linux ? '_linux' : ''}_${size.width.toInt()}x'
            '${size.height.toInt()}';

        testWidgets('one_mob_over_a_dialog_on_the_chart_$where', (
          tester,
        ) async {
          await pump(tester, size: size, ui: ui, linux: linux);
          expect(_mob.hitTestable(), findsOneWidget);
          openConfirm(chartContext(tester));
          await settleSome(tester);
          expect(find.byKey(const Key('someDialog')), findsOneWidget);
          await oneMobThatWorks(tester, 'dialog on the chart');
          // The dialog is left be.
          expect(find.byKey(const Key('someDialog')), findsOneWidget);
        });

        testWidgets('one_mob_over_a_dialog_on_a_page_$where', (tester) async {
          api.routes['r1'] = const RouteDto(
            id: 'r1',
            name: 'Harbour',
            points: [
              WaypointDto(id: 'a', name: 'WP1', pos: _boat),
              WaypointDto(
                id: 'b',
                name: 'WP2',
                pos: LatLonDto(lat: 19.0, lon: 72.7),
              ),
            ],
          );
          await pump(tester, size: size, ui: ui, linux: linux);
          await openPlace(tester, 'routes');
          expect(find.text('Harbour'), findsOneWidget);
          expect(_mob.hitTestable(), findsOneWidget, reason: 'page alone');
          await tester.tap(find.byKey(const Key('routeRow_r1')));
          await settleSome(tester);
          await tester.tap(
            find.descendant(
              of: find.byKey(const Key('routeRow_r1')),
              matching: find.byTooltip('More'),
            ),
          );
          await settleSome(tester);
          await tester.tap(find.byKey(const Key('delete_r1')));
          await settleSome(tester);
          expect(find.text('Delete route?'), findsOneWidget);
          await oneMobThatWorks(tester, 'Delete route? on a page');
        });

        testWidgets('one_mob_over_a_popup_menu_$where', (tester) async {
          await pump(tester, size: size, ui: ui, linux: linux);
          await openPlace(tester, 'routes');
          await tester.tap(find.byKey(const Key('pageMenu')));
          await settleSome(tester);
          expect(find.byKey(const Key('importGpxButton')), findsOneWidget);
          await oneMobThatWorks(tester, 'pop-up menu on a page');
          expect(find.byKey(const Key('importGpxButton')), findsOneWidget);
        });

        for (final (kind, modal) in _kinds) {
          testWidgets('one_mob_over_a_sheet_with_its_own_mob_$kind$where', (
            tester,
          ) async {
            await pump(tester, size: size, ui: ui, linux: linux);
            unawaited(
              showDhruvaSheet<void>(
                context: chartContext(tester),
                modal: modal,
                builder: (_) =>
                    const SizedBox(key: Key('aSheet'), height: 40, width: 100),
              ),
            );
            await settleSome(tester);
            expect(find.byKey(const Key('aSheet')), findsOneWidget);
            expect(_mob, findsWidgets);
            // The sheet's own, and only that: not a second one on top.
            expect(
              find.descendant(of: _sheet(modal), matching: _mob),
              findsOneWidget,
            );
            await oneMobThatWorks(tester, 'sheet with its own MOB');
          });
        }

        testWidgets('never_zero_or_two_while_opening_and_closing_$where', (
          tester,
        ) async {
          await pump(tester, size: size, ui: ui, linux: linux);
          final context = chartContext(tester);
          void count(String when) =>
              expect(_mob.hitTestable(), findsOneWidget, reason: when);
          count('before');
          openConfirm(context);
          for (var i = 0; i < 30; i++) {
            await tester.pump(const Duration(milliseconds: 16));
            count('opening frame $i');
          }
          expect(find.byKey(const Key('someDialog')), findsOneWidget);
          Navigator.of(context).pop();
          for (var i = 0; i < 30; i++) {
            await tester.pump(const Duration(milliseconds: 16));
            count('closing frame $i');
          }
          expect(find.byKey(const Key('someDialog')), findsNothing);
          count('after');
        });

        testWidgets('mob_over_dialog_clears_strips_and_banner_$where', (
          tester,
        ) async {
          api.boat = true;
          api.config = const AnchorConfigDto(anchor: _boat, radiusM: 40);
          api.anchor = _watching;
          api.simulating.value = true;
          final off = ValueNotifier<GpsOff?>(GpsOff.locationOff);
          addTearDown(off.dispose);
          await pump(tester, size: size, ui: ui, linux: linux, gpsOff: off);
          final banner = find.text('SIMULATOR — not real GPS');
          final strips = [
            find.byKey(const Key('gpsOffBanner')),
            find.byKey(const Key('anchorStrip')),
            banner,
          ];
          for (final f in strips) {
            expect(f, findsOneWidget);
            expect(f.hitTestable(), findsOneWidget);
          }
          openConfirm(chartContext(tester));
          await settleSome(tester);
          expect(find.byKey(const Key('someDialog')), findsOneWidget);
          expect(_mob.hitTestable(), findsOneWidget);
          final mob = tester.getRect(_mob.hitTestable());
          for (final f in strips) {
            expect(f, findsOneWidget, reason: 'still showing');
            expect(tester.getRect(f).overlaps(mob), isFalse, reason: '$f');
          }
          await oneMobThatWorks(tester, 'dialog with strips');
        });

        for (final onPage in [false, true]) {
          testWidgets('resizing_across_the_cut_off_with_a_dialog_open_'
              '${onPage ? 'on_a_page' : 'on_the_chart'}_$where', (
            tester,
          ) async {
            api.boat = true;
            api.config = const AnchorConfigDto(anchor: _boat, radiusM: 40);
            api.anchor = _watching;
            api.simulating.value = true;
            final off = ValueNotifier<GpsOff?>(GpsOff.locationOff);
            addTearDown(off.dispose);
            await pump(
              tester,
              size: const Size(360, 640),
              ui: ui,
              linux: linux,
              gpsOff: off,
            );
            if (onPage) {
              api.routes['r1'] = const RouteDto(
                id: 'r1',
                name: 'Harbour',
                points: [WaypointDto(id: 'a', name: 'WP1', pos: _boat)],
              );
              await openPlace(tester, 'routes');
              await tester.tap(find.byKey(const Key('routeRow_r1')));
              await settleSome(tester);
              // The safety strips above the page (#124) leave the list less
              // room: the open row's buttons may need a scroll.
              final more = find.descendant(
                of: find.byKey(const Key('routeRow_r1')),
                matching: find.byTooltip('More'),
              );
              await tester.ensureVisible(more);
              await settleSome(tester);
              await tester.tap(more);
              await settleSome(tester);
              await tester.ensureVisible(find.byKey(const Key('delete_r1')));
              await settleSome(tester);
              await tester.tap(find.byKey(const Key('delete_r1')));
            } else {
              openConfirm(chartContext(tester));
            }
            await settleSome(tester);
            final guarded = [
              find.byKey(const Key('gpsOffBanner')),
              find.byKey(const Key('anchorStrip')),
              find.text('SIMULATOR — not real GPS'),
            ];
            void check(String when, {required bool settled}) {
              expect(_mob.hitTestable(), findsOneWidget, reason: when);
              final working = tester.getRect(_mob.hitTestable());
              final sizes = DhruvaSizes.of(
                tester.element(find.byType(Scaffold).first),
              );
              expect(
                working.size,
                Size.square(sizes.mobButton),
                reason: '$when: full size',
              );
              for (final f in guarded) {
                for (final e in f.evaluate()) {
                  final r = tester.getRect(
                    find.byElementPredicate((x) => x == e),
                  );
                  expect(r.overlaps(working), isFalse, reason: '$when: $f');
                }
              }
              if (settled) {
                // Every MOB button in the tree is in the one place.
                for (final e in _mob.evaluate()) {
                  final r = tester.getRect(
                    find.byElementPredicate((x) => x == e),
                  );
                  expect(r, working, reason: '$when: the covered MOB place');
                }
              }
            }

            check('narrow at first', settled: true);
            for (final to in [
              const Size(1280, 800),
              const Size(360, 640),
              const Size(1280, 800),
              const Size(360, 640),
            ]) {
              tester.view.physicalSize = to;
              for (var i = 0; i < 12; i++) {
                await tester.pump(const Duration(milliseconds: 16));
                check('${to.width.toInt()} frame $i', settled: false);
              }
              await settleSome(tester);
              check('${to.width.toInt()} settled', settled: true);
            }
            await oneMobThatWorks(tester, 'after the resizes');
          });
        }

        for (final (kind, modal) in _kinds) {
          testWidgets(
            'one_mob_over_a_dialog_over_a_sheet_with_its_own_mob_$kind$where',
            (tester) async {
              await pump(tester, size: size, ui: ui, linux: linux);
              unawaited(
                showDhruvaSheet<void>(
                  context: chartContext(tester),
                  modal: modal,
                  builder: (_) => const SizedBox(
                    key: Key('aSheet'),
                    height: 40,
                    width: 100,
                  ),
                ),
              );
              await settleSome(tester);
              final own = tester.getRect(
                find.descendant(of: _sheet(modal), matching: _mob),
              );
              openConfirm(tester.element(find.byKey(const Key('aSheet'))));
              await settleSome(tester);
              expect(find.byKey(const Key('someDialog')), findsOneWidget);
              expect(tester.getRect(_mob.hitTestable()), own);
              await oneMobThatWorks(tester, 'dialog over a sheet');
            },
          );
        }

        testWidgets('anchor_alarm_over_a_dialog_is_on_top_$where', (
          tester,
        ) async {
          api.boat = true;
          api.config = const AnchorConfigDto(anchor: _boat, radiusM: 40);
          api.anchor = _watching;
          await pump(tester, size: size, ui: ui, linux: linux);
          openConfirm(chartContext(tester));
          await settleSome(tester);
          expect(_mob.hitTestable(), findsOneWidget);
          api.emitAnchor(
            const AnchorStateDto(
              kind: AnchorStateKind.dragging,
              isAlarm: true,
              distanceM: 87,
            ),
          );
          await settleSome(tester);
          final alarm = find.byKey(const Key('alarmScreen'));
          expect(alarm, findsOneWidget);
          // The alarm is on top: its Stop is full size and reachable, and
          // the one MOB that can be pressed is the alarm's own.
          final stop = find.byKey(const Key('stopAlarmButton'));
          expect(stop.hitTestable(), findsOneWidget);
          expect(
            tester.getSize(stop.hitTestable()).height,
            greaterThanOrEqualTo(56),
          );
          expect(
            find.descendant(of: alarm, matching: _mob).hitTestable(),
            findsOneWidget,
          );
          expect(_mob.hitTestable(), findsOneWidget);
          expect(
            tester.getRect(_mob.hitTestable()).overlaps(tester.getRect(stop)),
            isFalse,
          );
        });

        testWidgets('night_mob_over_a_dialog_has_no_white_$where', (
          tester,
        ) async {
          const white = Color(0xFFFFFFFF);
          await pump(
            tester,
            size: size,
            ui: ui,
            linux: linux,
            mode: ColourModeDto.night,
          );
          openConfirm(chartContext(tester));
          await settleSome(tester);
          expect(_mob.hitTestable(), findsOneWidget);
          final inside = find.descendant(
            of: _mob.hitTestable(),
            matching: find.byWidgetPredicate((_) => true),
          );
          for (final e in inside.evaluate()) {
            final w = e.widget;
            if (w is DecoratedBox && w.decoration is BoxDecoration) {
              expect((w.decoration as BoxDecoration).color, isNot(white));
            }
            if (w is Icon) {
              expect(w.color ?? IconTheme.of(e).color, isNot(white));
            }
          }
        });
      }
    }
  }
}
