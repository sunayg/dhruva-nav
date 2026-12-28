// SPDX-License-Identifier: GPL-3.0-or-later

// #128: on a narrow window, while an ordinary page opens or closes (it used
// to slide in, with no MOB to press for about 110 ms), exactly one MOB
// button can be pressed in every frame, and a hold on it, started right
// after the page opens or closes, starts MOB.

import 'package:dhruva/app.dart';
import 'package:dhruva/layout/places.dart';
import 'package:dhruva/mob/mob_watch.dart' show mobHoldDuration;
import 'package:dhruva/settings/ui_prefs.dart';
import 'package:dhruva/widgets/dhruva_page.dart';
import 'package:flutter/foundation.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';

import 'package:dhruva_fakes/fake_engine_api.dart';

final _mob = find.byKey(const Key('mobButton'));

/// A phone, a phone held sideways and a small laptop window.
const _sizes = [Size(360, 640), Size(640, 360), Size(800, 600)];

const _frame = Duration(milliseconds: 16);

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

  for (final ui in [UiSize.comfortable, UiSize.compact]) {
    for (final linux in [false, true]) {
      for (final size in _sizes) {
        final where =
            '${ui.name}${linux ? '_linux' : ''}_${size.width.toInt()}x'
            '${size.height.toInt()}';

        Future<void> pump(WidgetTester tester) async {
          tester.view.devicePixelRatio = 1;
          tester.view.physicalSize = size;
          addTearDown(tester.view.reset);
          if (linux) {
            debugDefaultTargetPlatformOverride = TargetPlatform.linux;
            addTearDown(() => debugDefaultTargetPlatformOverride = null);
          }
          await tester.pumpWidget(DhruvaApp(api: api, initialSize: ui));
          await tester.pump(const Duration(milliseconds: 100));
        }

        BuildContext chartContext(WidgetTester tester) =>
            tester.element(find.byType(Scaffold).first);

        /// Opens a plain page from [context], as the menu's places do.
        void openPage(BuildContext context, {String title = 'A page'}) =>
            openPlace<void>(
              context,
              (c) => DhruvaPage(
                api: api,
                title: title,
                child: SizedBox(key: Key('body_$title')),
              ),
            );

        /// Every frame until the slide is over has one MOB to press.
        Future<void> oneMobEveryFrame(WidgetTester tester, String when) async {
          for (var i = 0; i < 40; i++) {
            await tester.pump(_frame);
            expect(tester.takeException(), isNull, reason: '$when frame $i');
            expect(
              _mob.hitTestable(),
              findsOneWidget,
              reason: '$when frame $i',
            );
          }
        }

        testWidgets('one_mob_every_frame_page_opens_and_closes_$where', (
          tester,
        ) async {
          await pump(tester);
          expect(_mob.hitTestable(), findsOneWidget, reason: 'chart');
          openPage(chartContext(tester));
          await oneMobEveryFrame(tester, 'opening');
          expect(find.byKey(const Key('body_A page')), findsOneWidget);
          await tester.tap(find.byKey(const Key('backButton')));
          await oneMobEveryFrame(tester, 'closing');
          expect(find.byKey(const Key('body_A page')), findsNothing);
          expect(api.mobCalls, isEmpty);
        });

        testWidgets('one_mob_every_frame_page_over_a_page_$where', (
          tester,
        ) async {
          await pump(tester);
          openPage(chartContext(tester), title: 'First');
          await settleSome(tester);
          openPage(
            tester.element(find.byKey(const Key('body_First'))),
            title: 'Second',
          );
          await oneMobEveryFrame(tester, 'opening the second');
          await tester.tap(find.byKey(const Key('backButton')).last);
          await oneMobEveryFrame(tester, 'closing the second');
          expect(find.byKey(const Key('body_First')), findsOneWidget);
        });

        testWidgets('one_mob_every_frame_next_step_page_$where', (
          tester,
        ) async {
          await pump(tester);
          openPage(chartContext(tester), title: 'First');
          await settleSome(tester);
          final first = tester.element(find.byKey(const Key('body_First')));
          Navigator.of(first).pushReplacement(
            nextStepRoute<void>(
              first,
              (c) => DhruvaPage(
                api: api,
                title: 'Next',
                child: const SizedBox(key: Key('body_Next')),
              ),
            ),
          );
          await oneMobEveryFrame(tester, 'next step');
          expect(find.byKey(const Key('body_Next')), findsOneWidget);
          expect(find.byKey(const Key('body_First')), findsNothing);
          await tester.tap(find.byKey(const Key('backButton')));
          await oneMobEveryFrame(tester, 'closing the next step');
        });

        testWidgets('one_mob_every_frame_from_the_menu_$where', (tester) async {
          await pump(tester);
          // The menu is a sheet with its own MOB; its opening is not a page
          // (it has its own first frame with the sheet still off screen).
          await tester.tap(find.byKey(const Key('menuButton')));
          await settleSome(tester);
          final row = find.byKey(const Key('menuPlace_routes'));
          await tester.ensureVisible(row);
          await settleSome(tester);
          // The menu closes as the page opens.
          await tester.tap(row);
          await oneMobEveryFrame(tester, 'menu to Routes');
          expect(find.byKey(const Key('newRouteButton')), findsOneWidget);
          await tester.tap(find.byKey(const Key('backButton')));
          await oneMobEveryFrame(tester, 'Routes closing');
          expect(find.byKey(const Key('newRouteButton')), findsNothing);
        });

        for (final closing in [false, true]) {
          final what = closing ? 'closes' : 'opens';
          for (final atFrame in [1, 4]) {
            testWidgets('hold_while_a_page_${what}_frame_${atFrame}_$where', (
              tester,
            ) async {
              await pump(tester);
              openPage(chartContext(tester));
              if (closing) {
                await settleSome(tester);
                await tester.tap(find.byKey(const Key('backButton')));
              }
              for (var i = 0; i < atFrame; i++) {
                await tester.pump(_frame);
              }
              expect(_mob.hitTestable(), findsOneWidget, reason: 'at press');
              final g = await tester.startGesture(
                tester.getCenter(_mob.hitTestable()),
              );
              // Held still while the page goes on sliding, frame by frame.
              final frames = mobHoldDuration.inMilliseconds ~/ 16 + 2;
              for (var i = 0; i < frames; i++) {
                await tester.pump(_frame);
                expect(_mob.hitTestable(), findsOneWidget, reason: 'held $i');
              }
              await g.up();
              await tester.pump();
              expect(api.mobCalls, ['markMob']);
            });
          }
        }
      }
    }
  }
}
