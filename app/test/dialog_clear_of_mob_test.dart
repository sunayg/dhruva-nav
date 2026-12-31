// SPDX-License-Identifier: GPL-3.0-or-later

// The app draws the MOB button over a dialog at the covered button's place.
// The dialog keeps to a part of the screen free of it, so MOB never hides a
// title, the text or a button.

import 'dart:async';

import 'package:dhruva/gps/gps_off.dart';
import 'package:dhruva/app.dart';
import 'package:dhruva/engine/engine_api.dart';
import 'package:dhruva/settings/ui_prefs.dart';
import 'package:dhruva/widgets/dhruva_page.dart';
import 'package:flutter/foundation.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';

import 'package:dhruva_fakes/fake_alarm.dart';
import 'package:dhruva_fakes/fake_engine_api.dart';

const _sizes = [
  Size(360, 640),
  Size(412, 915),
  Size(640, 360),
  Size(800, 600),
  Size(1280, 800),
];

const _boat = LatLonDto(lat: 18.9, lon: 72.8);

/// A MOB with a mark still to be placed, its alarm silenced.
const _mobUp = MobStateDto(
  active: true,
  marks: [
    MobMarkDto(
      id: 'm1',
      number: 1,
      pressedAtMs: 1766000000000,
      pos: null,
      placedByHand: false,
      movedByHand: false,
      simulated: false,
      lastKnown: _boat,
      lastKnownAgeS: 60,
    ),
  ],
  targetId: 'm1',
  causes: [],
  sounding: false,
  elapsedS: 700,
  tickSeq: 1,
  restored: false,
  simulatorNote: false,
);

const _title = 'Delete the route "Harbour to the outer anchorage"?';
const _body =
    'The route and its twelve points are removed from this device. A route '
    'that has been deleted cannot be brought back, and no copy of it is kept.';

final _mob = find.byKey(const Key('mobButton')).hitTestable();
final _cancel = find.byKey(const Key('cancelButton'));
final _ok = find.byKey(const Key('confirmDeleteButton'));

Future<void> _settle(WidgetTester tester) async {
  await tester.pump();
  for (var i = 0; i < 6; i++) {
    await tester.pump(const Duration(milliseconds: 100));
  }
}

/// What is painted of the dialog, not the space Flutter keeps round it.
Finder get _surface => find
    .descendant(of: find.byType(Dialog), matching: find.byType(Material))
    .first;

bool _inside(Rect outer, Rect inner) =>
    inner.left >= outer.left - 0.1 &&
    inner.top >= outer.top - 0.1 &&
    inner.right <= outer.right + 0.1 &&
    inner.bottom <= outer.bottom + 0.1;

void main() {
  late FakeEngineApi api;

  setUp(() => api = FakeEngineApi());
  tearDown(() => api.close());

  Future<void> pump(
    WidgetTester tester, {
    required Size size,
    required UiSize ui,
    required bool linux,
    bool strips = false,
    double textScale = 1,
  }) async {
    tester.view.devicePixelRatio = 1;
    tester.view.physicalSize = size;
    addTearDown(tester.view.reset);
    tester.platformDispatcher.textScaleFactorTestValue = textScale;
    addTearDown(tester.platformDispatcher.clearTextScaleFactorTestValue);
    if (linux) debugDefaultTargetPlatformOverride = TargetPlatform.linux;
    final off = ValueNotifier<GpsOff?>(strips ? GpsOff.locationOff : null);
    addTearDown(off.dispose);
    api.boat = true;
    await tester.pumpWidget(
      DhruvaApp(
        api: api,
        initialSize: ui,
        gpsOff: off,
        alarmService: FakeAlarmService(),
        alarmPlayer: FakeAlarmPlayer(),
      ),
    );
    await tester.pump(const Duration(milliseconds: 100));
    if (strips) {
      // The MOB strip sits above the pages and dialogs' Navigator.
      api.emitMob(_mobUp);
      await _settle(tester);
      final toChart = find.byKey(const Key('mobChartButton'));
      if (toChart.evaluate().isNotEmpty) {
        await tester.tap(toChart);
        await _settle(tester);
      }
      expect(find.byKey(const Key('mobStrip')), findsOneWidget);
    }
  }

  BuildContext chart(WidgetTester tester) =>
      tester.element(find.byType(Scaffold).first);

  /// The dialog is clear of MOB and on screen, its text can be read (by
  /// scrolling if need be) and both [buttons] can be pressed.
  Future<void> check(
    WidgetTester tester, {
    required List<Finder> texts,
    required List<Finder> buttons,
  }) async {
    expect(_mob, findsOneWidget);
    final mob = tester.getRect(_mob);
    final screen =
        Offset.zero & tester.view.physicalSize / tester.view.devicePixelRatio;
    final keyboard = tester.view.viewInsets.bottom;
    final seen = Rect.fromLTRB(0, 0, screen.width, screen.height - keyboard);
    final surface = tester.getRect(_surface);
    expect(surface.overlaps(mob), isFalse, reason: 'dialog $surface, MOB $mob');
    expect(_inside(seen, surface), isTrue, reason: '$surface in $seen');
    for (final text in texts) {
      for (final end in [false, true]) {
        final scrolls = find.ancestor(
          of: text,
          matching: find.byType(Scrollable),
        );
        if (scrolls.evaluate().isNotEmpty) {
          final at = tester.state<ScrollableState>(scrolls.first).position;
          at.jumpTo(end ? at.maxScrollExtent : at.minScrollExtent);
          await tester.pump();
        }
        final r = tester.getRect(text);
        expect(
          r.left >= surface.left && r.right <= surface.right,
          isTrue,
          reason: '$text $r in $surface',
        );
        expect(
          end ? r.bottom <= surface.bottom : r.top >= surface.top,
          isTrue,
          reason: '$text $r in $surface, ${end ? 'end' : 'start'}',
        );
      }
    }
    for (final button in buttons) {
      expect(button.hitTestable(), findsOneWidget, reason: '$button');
      final r = tester.getRect(button);
      expect(_inside(surface, r), isTrue, reason: '$button $r in $surface');
      expect(r.height, greaterThanOrEqualTo(40));
    }
    expect(tester.takeException(), isNull);
  }

  void openConfirm(BuildContext context) =>
      unawaited(confirmDelete(context, title: _title, body: _body));

  for (final ui in [UiSize.comfortable, UiSize.compact]) {
    for (final linux in [false, true]) {
      for (final size in _sizes) {
        for (final strips in [false, true]) {
          final where =
              '${ui.name}${linux ? '_linux' : ''}_${size.width.toInt()}x'
              '${size.height.toInt()}${strips ? '_strips' : ''}';

          testWidgets('confirm_clear_of_mob_$where', (tester) async {
            await pump(
              tester,
              size: size,
              ui: ui,
              linux: linux,
              strips: strips,
            );
            openConfirm(chart(tester));
            await _settle(tester);
            await check(
              tester,
              texts: [find.text(_title), find.text(_body)],
              buttons: [_cancel, _ok],
            );
            // A wide window has MOB in the sidebar: nothing to dodge.
            if (size.width >= 1280) {
              expect(
                tester.getCenter(_surface).dx,
                closeTo(size.width / 2, strips ? size.width / 4 : 1),
              );
            }
            await tester.tap(_cancel);
            await _settle(tester);
            expect(find.byType(AlertDialog), findsNothing);
            debugDefaultTargetPlatformOverride = null;
          });
        }

        final where =
            '${ui.name}${linux ? '_linux' : ''}_${size.width.toInt()}x'
            '${size.height.toInt()}';

        testWidgets('ask_text_with_keyboard_$where', (tester) async {
          await pump(tester, size: size, ui: ui, linux: linux);
          unawaited(
            askText(chart(tester), title: 'Rename route', initial: 'Harbour'),
          );
          await _settle(tester);
          // It comes up under the open dialog, and MOB moves with the chart.
          tester.view.viewInsets = FakeViewPadding(
            bottom: size.height < 500 ? 150 : 300,
          );
          await _settle(tester);
          await check(
            tester,
            // Low over the keyboard: no title, the field with the buttons.
            texts: [if (size.height >= 500) find.text('Rename route')],
            buttons: [find.byKey(const Key('okButton'))],
          );
          final field = find.byKey(const Key('nameField'));
          await tester.ensureVisible(field);
          await _settle(tester);
          expect(field.hitTestable(), findsOneWidget);
          expect(tester.getRect(field).overlaps(tester.getRect(_mob)), isFalse);
          debugDefaultTargetPlatformOverride = null;
        });

        testWidgets('confirm_at_200_percent_text_$where', (tester) async {
          // The chart under the dialog has its own trouble with text this
          // big (the instrument strip); only the dialog is judged here.
          final errors = <String>[];
          final report = FlutterError.onError;
          FlutterError.onError = (e) => errors.add(e.toString());
          await pump(tester, size: size, ui: ui, linux: linux, textScale: 2);
          openConfirm(chart(tester));
          await _settle(tester);
          FlutterError.onError = report;
          expect(
            errors.where((e) => !e.contains('instrument_strip.dart')),
            isEmpty,
          );
          await check(
            tester,
            texts: [find.text(_title), find.text(_body)],
            buttons: [_cancel, _ok],
          );
          debugDefaultTargetPlatformOverride = null;
        });

        testWidgets('place_mob_here_clear_of_mob_$where', (tester) async {
          await pump(tester, size: size, ui: ui, linux: linux, strips: true);
          final place = find.byKey(const Key('mobStripPlaceButton'));
          await tester.ensureVisible(place);
          await _settle(tester);
          await tester.tap(place);
          await _settle(tester);
          await tester.tap(find.byKey(const Key('pickPlaceButton')));
          await _settle(tester);
          // No question is asked: the mark is placed, and MOB stays clear.
          expect(find.byType(AlertDialog), findsNothing);
          expect(api.mobCalls, contains('moveMobMark'));
          expect(_mob, findsOneWidget);
          final message = find
              .descendant(
                of: find.byType(SnackBar),
                matching: find.byType(Material),
              )
              .first;
          expect(
            tester.getRect(message).overlaps(tester.getRect(_mob)),
            isFalse,
          );
          debugDefaultTargetPlatformOverride = null;
        });
      }
    }
  }

  // The window turns under an open dialog: it follows MOB.
  testWidgets('follows_mob_when_the_phone_turns', (tester) async {
    await pump(
      tester,
      size: const Size(360, 640),
      ui: UiSize.comfortable,
      linux: false,
    );
    openConfirm(chart(tester));
    await _settle(tester);
    for (final to in const [
      Size(640, 360),
      Size(1280, 800),
      Size(412, 915),
      Size(360, 640),
    ]) {
      tester.view.physicalSize = to;
      await _settle(tester);
      await check(
        tester,
        texts: [find.text(_title), find.text(_body)],
        buttons: [_cancel, _ok],
      );
    }
    // Nothing changes: no more frames are asked for.
    await tester.pumpAndSettle();
    expect(tester.binding.hasScheduledFrame, isFalse);
  });

  // A dialog over a full page: the page header's MOB.
  testWidgets('dialog_over_a_page_is_clear_of_its_mob', (tester) async {
    await pump(
      tester,
      size: const Size(360, 640),
      ui: UiSize.comfortable,
      linux: false,
    );
    api.routes['r1'] = const RouteDto(
      id: 'r1',
      name: 'Harbour',
      points: [WaypointDto(id: 'a', name: 'WP1', pos: _boat)],
    );
    await tester.tap(find.byKey(const Key('menuButton')));
    await _settle(tester);
    await tester.tap(find.byKey(const Key('menuPlace_routes')));
    await _settle(tester);
    await tester.tap(find.byKey(const Key('routeRow_r1')));
    await _settle(tester);
    await tester.tap(
      find.descendant(
        of: find.byKey(const Key('routeRow_r1')),
        matching: find.byTooltip('More'),
      ),
    );
    await _settle(tester);
    await tester.tap(find.byKey(const Key('delete_r1')));
    await _settle(tester);
    await check(
      tester,
      texts: [find.text('Delete route?')],
      buttons: [_cancel, _ok],
    );
  });
}
